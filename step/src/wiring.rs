//! Wiring layer 4 (doc/contract.md 4, G9): merge `Wiring` announcements
//! over the topics of layers 1–3. Only entries for the node's own step and
//! for ports it has count; each announcement is the full table.

use std::collections::BTreeMap;

/// Direction of a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Direction {
    Input,
    Output,
}

/// One `WiringEntry`, ROS-free.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub step: String,
    pub port: String,
    pub topic: String,
}

/// Topic of every port, by port name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortTopics {
    pub inputs: BTreeMap<String, String>,
    pub outputs: BTreeMap<String, String>,
}

/// A port whose topic changed: rebuild its publisher / subscriber.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub direction: Direction,
    pub port: String,
    pub topic: String,
}

/// Port topics of one step: layers 1–3 plus the last announcement.
#[derive(Debug, Clone)]
pub struct WiringState {
    step: String,
    enabled: bool,
    base: PortTopics,
    current: PortTopics,
}

impl WiringState {
    /// `step` = `scheduler.step`, `enabled` = `scheduler.wiring.enabled`,
    /// `base` = the topics of layers 1–3.
    pub fn new(step: &str, enabled: bool, base: PortTopics) -> Self {
        Self {
            step: step.to_string(),
            enabled,
            current: base.clone(),
            base,
        }
    }

    /// Current topic of every port.
    pub fn topics(&self) -> &PortTopics {
        &self.current
    }

    /// Apply a full wiring table; returns the ports whose topic changed
    /// (inputs, then outputs, by port name). Ignored when disabled.
    pub fn apply(&mut self, table: &[Entry]) -> Vec<Change> {
        if !self.enabled {
            return Vec::new();
        }
        let mut target = self.base.clone();
        for entry in table.iter().filter(|e| e.step == self.step) {
            // An entry has no direction (port names are unique per module,
            // G8). A node that still uses one name on both sides, as the
            // template's example node does (`data`), gets its input moved.
            let topic = match target.inputs.get_mut(&entry.port) {
                Some(t) => Some(t),
                None => target.outputs.get_mut(&entry.port),
            };
            if let Some(topic) = topic {
                topic.clone_from(&entry.topic);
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
