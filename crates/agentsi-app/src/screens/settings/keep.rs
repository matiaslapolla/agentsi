//! The keep time of the voice models, in the section "Voice": how long the pill keeps a
//! model in memory after its last use, and the memory of the pill now.
//!
//! The core writes the choice in the settings and sends it to the pill (`voice.models.keep`).
//! The memory line reads `VmRSS` of the running `agentsi-pill` from `/proc`. It reads when the
//! section opens and after a change: at once, and once more after [`SETTLE`], when the pill has
//! dropped or loaded its models. It never reads on a repeating timer.

use agentsi_proto::voice_api::{KeepTime, ModelsKeep, ModelsKeepParams, ModelsKeepResult};
use agentsi_ui::kit::{self, Gap, layout};
use gpui_kit::*;

use super::{Load, SettingsScreen, named, problem, why};

/// A drop takes milliseconds and a load about 2 s, so the second read after a change waits this.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// What the section knows about the keep time and the pill.
pub(super) struct KeepState {
    keep: Load<KeepTime>,
    /// The resident memory of the pill in KB. `None` before the first read, `Some(None)` when
    /// no pill runs.
    pill_kb: Option<Option<u64>>,
    /// The refusal of the last change.
    error: Option<String>,
    /// Grows at each click, so a read that started before it does not show an old value.
    clicks: u64,
    /// The change that waits for the core. The core runs two calls at once, so the next change
    /// waits in `queued`, and the setting ends with the last click.
    sending: Option<KeepTime>,
    queued: Option<KeepTime>,
}

impl Default for KeepState {
    fn default() -> Self {
        KeepState {
            keep: Load::Loading,
            pill_kb: None,
            error: None,
            clicks: 0,
            sending: None,
            queued: None,
        }
    }
}

#[cfg(test)]
impl KeepState {
    pub(super) fn set_for_shot(&mut self) {
        self.keep = Load::Ready(KeepTime::FiveMinutes);
        self.pill_kb = Some(Some(143_360));
    }
}

pub fn label(keep: KeepTime) -> &'static str {
    match keep {
        KeepTime::OneMinute => "1 minute",
        KeepTime::FiveMinutes => "5 minutes",
        KeepTime::FifteenMinutes => "15 minutes",
        KeepTime::OneHour => "1 hour",
        KeepTime::Always => "Always, after the first use",
        KeepTime::Start => "Always, from the start",
    }
}

/// The resident memory of the first `agentsi-pill` process of this user, in KB.
fn pill_kb() -> Option<u64> {
    use std::os::unix::fs::MetadataExt as _;
    let me = std::fs::metadata("/proc/self").ok()?.uid();
    let mut pids: Vec<u32> = std::fs::read_dir("/proc")
        .ok()?
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    pids.sort_unstable();
    pids.into_iter().find_map(|pid| {
        let dir = std::path::PathBuf::from(format!("/proc/{pid}"));
        if std::fs::metadata(&dir).ok()?.uid() != me {
            return None;
        }
        let comm = std::fs::read_to_string(dir.join("comm")).ok()?;
        if comm.trim_end() != "agentsi-pill" {
            return None;
        }
        agentsi_proto::voice_api::rss_kb(&std::fs::read_to_string(dir.join("status")).ok()?)
    })
}

/// The line under the choice.
pub fn memory_line(kb: Option<u64>) -> String {
    match kb {
        Some(kb) => format!("The pill uses {} MB of memory now.", kb.div_ceil(1024)),
        None => "The pill does not run.".into(),
    }
}

impl SettingsScreen {
    /// Reads the keep time from the core, and the memory of the pill.
    pub(super) fn load_keep(&mut self, cx: &mut Context<Self>) {
        let call = self
            .core
            .read(cx)
            .link
            .call::<ModelsKeep>(&ModelsKeepParams { keep: None });
        let clicks = self.keep.clicks;
        cx.spawn(async move |this, cx| {
            let result = call.await.map(|r| r.keep).map_err(|e| why(&e));
            let _ = this.update(cx, |this, cx| this.keep_read(clicks, result, cx));
        })
        .detach();
        self.read_pill_memory(cx);
    }

    /// The answer of a read that started after `clicks` clicks. A click since then is newer.
    fn keep_read(&mut self, clicks: u64, result: Result<KeepTime, String>, cx: &mut Context<Self>) {
        if clicks != self.keep.clicks || self.keep.sending.is_some() {
            return;
        }
        self.keep.keep.settle(result);
        cx.notify();
    }

    /// Reads `/proc` off the main thread.
    pub(super) fn read_pill_memory(&mut self, cx: &mut Context<Self>) {
        let read = cx.background_spawn(async move { pill_kb() });
        cx.spawn(async move |this, cx| {
            let kb = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.keep.pill_kb != Some(kb) {
                    this.keep.pill_kb = Some(kb);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn set_keep(&mut self, keep: KeepTime, cx: &mut Context<Self>) {
        self.keep.clicks += 1;
        if self.keep.sending.is_some() {
            self.keep.queued = Some(keep);
            cx.notify();
        } else {
            self.send_keep(keep, cx);
        }
    }

    fn send_keep(&mut self, keep: KeepTime, cx: &mut Context<Self>) {
        self.keep.sending = Some(keep);
        let call = self
            .core
            .read(cx)
            .link
            .call::<ModelsKeep>(&ModelsKeepParams { keep: Some(keep) });
        cx.spawn(async move |this, cx| {
            let result = call.await.map_err(|e| why(&e));
            let _ = this.update(cx, |this, cx| this.keep_set(result, cx));
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| this.read_pill_memory(cx));
        })
        .detach();
    }

    /// The answer of a change. A change that waits goes out now.
    fn keep_set(&mut self, result: Result<ModelsKeepResult, String>, cx: &mut Context<Self>) {
        self.keep.sending = None;
        match result {
            Ok(r) => {
                self.keep.keep = Load::Ready(r.keep);
                self.keep.error = None;
            }
            Err(e) => self.keep.error = Some(e),
        }
        if let Some(keep) = self.keep.queued.take() {
            self.send_keep(keep, cx);
        }
        self.read_pill_memory(cx);
        cx.notify();
    }

    /// The choice "Keep the models in memory", and the memory line under it.
    pub(super) fn keep_choice(&self, cx: &mut Context<Self>) -> Div {
        let id = "voice-models-keep";
        let select = |now| {
            kit::Select::new(
                id,
                "Keep the models in memory",
                KeepTime::ALL.map(label),
                now,
            )
        };
        let choice = match &self.keep.keep {
            Load::Loading => select(None).loading(),
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_keep(cx));
                select(None).error(e.clone(), retry)
            }
            Load::Ready(current) => {
                // A choice that waits for the core shows at once.
                let current = self.keep.queued.or(self.keep.sending).unwrap_or(*current);
                let choose = self.on(cx, |this, i: usize, _, cx| {
                    this.set_keep(KeepTime::ALL[i], cx)
                });
                select(KeepTime::ALL.iter().position(|k| *k == current)).on_choose(choose)
            }
        };
        let memory = self.keep.pill_kb.map(memory_line);
        layout::column(Gap::Tight)
            .child(named(id, choice))
            .child(kit::Text::meta(
                "A model loads at its first use, which takes about 2 s, and leaves the memory \
                 after this time with no use.",
            ))
            .children(memory.map(|line| named("voice-models-memory", kit::Text::meta(line))))
            .children(problem(self.keep.error.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::{KeepTime, ModelsKeepResult, label, memory_line};
    use crate::screens::parts::Load;
    use crate::screens::settings::Section;
    use crate::screens::settings::tests::support::{pick, setup};
    use gpui::TestAppContext;
    use std::io::Read as _;

    /// What the app wrote to the core within a second.
    fn sent(core_end: &mut std::os::unix::net::UnixStream, want: &str) -> String {
        core_end.set_nonblocking(true).unwrap();
        let mut text = String::new();
        for _ in 0..50 {
            let mut buf = [0u8; 4096];
            while let Ok(n) = core_end.read(&mut buf) {
                if n == 0 {
                    break;
                }
                text.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            if text.contains(want) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        text
    }

    #[gpui::test]
    fn the_section_shows_the_choice_and_the_memory_and_a_click_asks_the_core(
        cx: &mut TestAppContext,
    ) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, Section::Voice);
        t.screen.update(cx, |s, cx| {
            s.keep.keep = Load::Ready(KeepTime::FiveMinutes);
            s.keep.pill_kb = Some(Some(143_360));
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("voice-models-keep").is_some());
        assert!(cx.debug_bounds("voice-models-memory").is_some());
        // 5 minutes is the choice now, and the second one after it is 1 hour.
        pick(cx, "voice-models-keep", "down down enter");
        let text = sent(&mut t.core_end, "voice.models.keep");
        assert!(
            text.contains(r#""method":"voice.models.keep","params":{"keep":"1h"}"#),
            "{text}"
        );
    }

    fn keep_calls(text: &str) -> Vec<&str> {
        text.match_indices(r#""method":"voice.models.keep","params":"#)
            .map(|(at, m)| {
                let rest = &text[at + m.len()..];
                &rest[..rest.find('}').map_or(rest.len(), |end| end + 1)]
            })
            .collect()
    }

    #[gpui::test]
    fn a_read_that_started_before_a_click_does_not_show_the_old_value(cx: &mut TestAppContext) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, Section::Voice);
        sent(&mut t.core_end, "voice.models.keep");
        t.screen.update(cx, |s, cx| {
            let before = s.keep.clicks;
            s.set_keep(KeepTime::OneHour, cx);
            s.keep_set(
                Ok(ModelsKeepResult {
                    keep: KeepTime::OneHour,
                }),
                cx,
            );
            // The read of the open answers after the click, with the value before it.
            s.keep_read(before, Ok(KeepTime::FiveMinutes), cx);
            assert!(matches!(s.keep.keep, Load::Ready(KeepTime::OneHour)));
            // A read after the click shows what the core holds.
            let after = s.keep.clicks;
            s.keep_read(after, Ok(KeepTime::OneMinute), cx);
            assert!(matches!(s.keep.keep, Load::Ready(KeepTime::OneMinute)));
        });
    }

    #[gpui::test]
    fn two_quick_clicks_send_one_after_the_other_and_the_last_one_stays(cx: &mut TestAppContext) {
        let (mut t, cx) = setup(cx, None);
        t.open(cx, Section::Voice);
        sent(&mut t.core_end, "voice.models.keep");
        t.screen.update(cx, |s, cx| {
            s.keep.keep = Load::Ready(KeepTime::FiveMinutes);
            s.set_keep(KeepTime::OneHour, cx);
            s.set_keep(KeepTime::Always, cx);
            s.set_keep(KeepTime::OneMinute, cx);
        });
        let text = sent(&mut t.core_end, r#""keep":"1h""#);
        assert_eq!(keep_calls(&text), [r#"{"keep":"1h"}"#], "the next waits");
        // The answer of the first does not undo the click that waits, and sends it.
        t.screen.update(cx, |s, cx| {
            s.keep_set(
                Ok(ModelsKeepResult {
                    keep: KeepTime::OneHour,
                }),
                cx,
            );
            assert!(matches!(s.keep.keep, Load::Ready(KeepTime::OneHour)));
            assert_eq!(s.keep.sending, Some(KeepTime::OneMinute));
        });
        let text = sent(&mut t.core_end, r#""keep":"1m""#);
        assert_eq!(keep_calls(&text), [r#"{"keep":"1m"}"#]);
        t.screen.update(cx, |s, cx| {
            s.keep_set(
                Ok(ModelsKeepResult {
                    keep: KeepTime::OneMinute,
                }),
                cx,
            );
            assert!(matches!(s.keep.keep, Load::Ready(KeepTime::OneMinute)));
            assert_eq!((s.keep.sending, s.keep.queued), (None, None));
        });
        assert!(keep_calls(&sent(&mut t.core_end, "never")).is_empty());
    }

    #[test]
    fn the_memory_line_gives_whole_mb() {
        assert_eq!(
            memory_line(Some(143_360)),
            "The pill uses 140 MB of memory now."
        );
        assert_eq!(memory_line(None), "The pill does not run.");
    }

    #[test]
    fn each_keep_time_has_a_label() {
        let labels: Vec<_> = KeepTime::ALL.into_iter().map(label).collect();
        assert_eq!(
            labels,
            [
                "1 minute",
                "5 minutes",
                "15 minutes",
                "1 hour",
                "Always, after the first use",
                "Always, from the start"
            ]
        );
    }
}
