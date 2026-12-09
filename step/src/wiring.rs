use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Direction {
    Input,
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub step: String,
    pub port: String,
    pub topic: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortTopics {
    pub inputs: BTreeMap<String, String>,
    pub outputs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub direction: Direction,
    pub port: String,
    pub topic: String,
}

#[derive(Debug, Clone)]
pub struct WiringState {
    step: String,
    enabled: bool,
    base: PortTopics,
    current: PortTopics,
}

impl WiringState {
    pub fn new(step: &str, enabled: bool, base: PortTopics) -> Self {
        Self {
            step: step.to_string(),
            enabled,
            current: base.clone(),
            base,
        }
    }

    pub fn topics(&self) -> &PortTopics {
        &self.current
    }

    pub fn apply(&mut self, table: &[Entry]) -> Vec<Change> {
        if !self.enabled {
            return Vec::new();
        }
        let mut target = self.base.clone();
        for entry in table.iter().filter(|e| e.step == self.step) {
            for side in [&mut target.inputs, &mut target.outputs] {
                if let Some(topic) = side.get_mut(&entry.port) {
                    topic.clone_from(&entry.topic);
                }
            }
        }
        let mut changes = Vec::new();
        let sides = [
            (Direction::Input, &target.inputs, &self.current.inputs),
            (Direction::Output, &target.outputs, &self.current.outputs),
        ];
        for (direction, new, old) in sides {
            for (port, topic) in new {
                if old.get(port) != Some(topic) {
                    changes.push(Change {
                        direction,
                        port: port.clone(),
                        topic: topic.clone(),
                    });
                }
            }
        }
        self.current = target;
        changes
    }
}
