//! The steps of a turn that still run. Both adapters use it, so that no step stays open after
//! its turn.

use super::{Event, Step, StepStatus};
use std::time::Instant;

/// The bytes of output that a step keeps. The end of an output holds the error.
const OUTPUT_KEEP: usize = 16 * 1024;
const TITLE_CHARS: usize = 200;

#[derive(Default)]
pub struct Steps(Vec<(Step, Instant)>);

impl Steps {
    pub fn get(&self, id: &str) -> Option<&Step> {
        self.0.iter().map(|(s, _)| s).find(|s| s.id == id)
    }

    /// Records the state of a step and gives its event.
    pub fn put(&mut self, mut step: Step) -> Event {
        step.title = title(&step.title);
        step.output = step.output.filter(|o| !o.is_empty()).map(tail);
        let at = self.0.iter().position(|(s, _)| s.id == step.id);
        if step.status == StepStatus::Running {
            match at {
                Some(i) => self.0[i].0 = step.clone(),
                None => self.0.push((step.clone(), Instant::now())),
            }
        } else if let Some(i) = at {
            let (_, started) = self.0.remove(i);
            step.ms = step.ms.or(Some(started.elapsed().as_millis() as u64));
        }
        Event::Step(step)
    }

    /// Ends every step that runs, because the turn ended.
    pub fn stop(&mut self) -> Vec<Event> {
        self.0
            .drain(..)
            .map(|(mut step, started)| {
                step.status = StepStatus::Stopped;
                step.ms = Some(started.elapsed().as_millis() as u64);
                Event::Step(step)
            })
            .collect()
    }
}

/// One line for a screen.
pub fn title(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TITLE_CHARS {
        return line;
    }
    line.chars().take(TITLE_CHARS - 1).chain(['…']).collect()
}

fn tail(text: String) -> String {
    if text.len() <= OUTPUT_KEEP {
        return text;
    }
    let mut from = text.len() - OUTPUT_KEEP;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    format!("…{}", &text[from..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::StepKind;

    fn step(status: StepStatus, output: &str) -> Step {
        Step {
            id: "a".into(),
            kind: StepKind::Command,
            title: "ls\n  -la".into(),
            status,
            ms: None,
            output: Some(output.into()),
            files: Vec::new(),
        }
    }

    #[test]
    fn a_step_gets_one_line_a_time_and_the_end_of_its_output() {
        let mut steps = Steps::default();
        steps.put(step(StepStatus::Running, ""));
        let long = format!("{}é the error", "é".repeat(OUTPUT_KEEP));
        let Event::Step(done) = steps.put(step(StepStatus::Done, &long)) else {
            panic!()
        };
        assert_eq!(done.title, "ls -la");
        assert!(done.ms.is_some());
        let output = done.output.unwrap();
        assert!(output.len() <= OUTPUT_KEEP + 3 && output.ends_with("the error"));
        assert!(steps.stop().is_empty());
    }

    #[test]
    fn a_step_that_runs_stops_with_its_turn() {
        let mut steps = Steps::default();
        steps.put(step(StepStatus::Running, ""));
        let stopped = steps.stop();
        assert!(
            matches!(&stopped[..], [Event::Step(s)] if s.status == StepStatus::Stopped && s.ms.is_some())
        );
        assert!(steps.get("a").is_none());
    }
}
