//! The microphone and the speaker of the voice: the settings `pill.input` and `pill.output`. The
//! list comes from the sound system of this machine, off the UI thread.

use agentsi_ui::kit::{self, layout};
use cpal::traits::{DeviceTrait as _, HostTrait as _};
use gpui_kit::*;
use serde_json::Value;

use super::{Load, SettingsScreen, named, problem};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    Input,
    Output,
}

impl Way {
    const fn key(self) -> &'static str {
        match self {
            Way::Input => "pill.input",
            Way::Output => "pill.output",
        }
    }
    const fn label(self) -> &'static str {
        match self {
            Way::Input => "Microphone",
            Way::Output => "Speaker",
        }
    }
}

/// The id and the name of a device. The setting holds the id, as the pill reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Default)]
pub(super) struct Devices {
    pub input: Vec<Device>,
    pub output: Vec<Device>,
}

pub(super) type DevicesState = Load<Devices>;

fn list() -> Result<Devices, String> {
    let host = cpal::default_host();
    let describe = |d: cpal::Device| {
        Some(Device {
            id: d.id().ok()?.to_string(),
            name: d.description().ok()?.name().to_owned(),
        })
    };
    Ok(Devices {
        input: host
            .input_devices()
            .map_err(|e| e.to_string())?
            .filter_map(describe)
            .collect(),
        output: host
            .output_devices()
            .map_err(|e| e.to_string())?
            .filter_map(describe)
            .collect(),
    })
}

/// The names of the choice, the value of each one, and the place of `now`. The first one is the
/// device of the system. A stored device that is not here now stays in the choice.
fn choices(all: &[Device], now: Option<&str>) -> (Vec<String>, Vec<Value>, usize) {
    let mut names = vec!["The default of the system".to_string()];
    let mut values = vec![Value::Null];
    for d in all {
        // Two devices of one name need their ids.
        let same = all.iter().filter(|o| o.name == d.name).count() > 1;
        names.push(if same {
            format!("{} ({})", d.name, d.id)
        } else {
            d.name.clone()
        });
        values.push(d.id.clone().into());
    }
    let Some(now) = now.map(str::trim).filter(|n| !n.is_empty()) else {
        return (names, values, 0);
    };
    // The pill also takes a name, or a part of one.
    let part = now.to_lowercase();
    let mut like = all
        .iter()
        .enumerate()
        .filter(|(_, d)| d.name.to_lowercase().contains(&part));
    let at = all.iter().position(|d| d.id == now).or_else(|| {
        like.next()
            .map(|(i, _)| i)
            .filter(|_| like.next().is_none())
    });
    let at = match at {
        Some(i) => i + 1,
        None => {
            names.push(format!("{now}, not connected"));
            values.push(now.into());
            names.len() - 1
        }
    };
    (names, values, at)
}

impl SettingsScreen {
    pub(super) fn load_devices(&mut self, cx: &mut Context<Self>) {
        // A test machine has no sound system, and a test gives the list itself.
        if cfg!(test) {
            return;
        }
        let read = cx.background_spawn(async { list() });
        cx.spawn(async move |this, cx| {
            let found = read.await;
            let _ = this.update(cx, |this, cx| {
                this.devices.settle(found);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn device_choice(&self, way: Way, cx: &mut Context<Self>) -> Div {
        let (key, label) = (way.key(), way.label());
        let select = |names: Vec<String>, at| kit::Select::new(key, label, names, at);
        let devices = match &self.devices {
            Load::Loading => return named(key, select(Vec::new(), None).loading()),
            Load::Failed(e) => {
                let retry = self.press(cx, |this, _, cx| this.load_devices(cx));
                return named(key, select(Vec::new(), None).error(e.clone(), retry));
            }
            Load::Ready(d) => d,
        };
        let all = match way {
            Way::Input => &devices.input,
            Way::Output => &devices.output,
        };
        let now = self.voice.values.get(key).and_then(Value::as_str);
        let (names, values, at) = choices(all, now);
        let choose = self.on(cx, move |this, i: usize, _, cx| {
            this.set_voice_value(key, values[i].clone(), cx)
        });
        layout::column(kit::Gap::Tight)
            .child(named(
                key,
                select(names, Some(at)).searchable().on_choose(choose),
            ))
            .children(problem(self.refusal(key)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Device, Value, choices};

    fn device(id: &str, name: &str) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn the_choice_has_the_stored_device_by_id_by_name_or_as_not_connected() {
        let all = [
            device("alsa:a", "Built-in Audio"),
            device("alsa:b", "USB Headset"),
            device("alsa:c", "USB Headset"),
        ];
        let at = |now| {
            let (names, values, at) = choices(&all, now);
            (names[at].clone(), values[at].clone())
        };
        assert_eq!(at(None), ("The default of the system".into(), Value::Null));
        assert_eq!(at(Some("alsa:b")).0, "USB Headset (alsa:b)");
        assert_eq!(at(Some("built-in")).1, "alsa:a");
        let lost = at(Some("HDMI"));
        assert_eq!(lost, ("HDMI, not connected".into(), "HDMI".into()));
        // Two devices have the name, so it names neither.
        assert_eq!(at(Some("usb")).0, "usb, not connected");
    }
}
