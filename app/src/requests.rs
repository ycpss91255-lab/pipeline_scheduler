//! request_id -> pipeline name, kept by the outer layer (a core `LogRecord`
//! has no pipeline name).

use std::collections::HashMap;

use pipeline_scheduler_core::Action;

#[derive(Debug, Clone, Default)]
pub struct RequestPipelines {
    by_id: HashMap<String, String>,
}

impl RequestPipelines {
    /// Remember the request accepted among the actions of a `Run` of `pipeline`.
    pub fn on_run(&mut self, pipeline: &str, actions: &[Action]) {
        for action in actions {
            if let Action::Accepted { request_id } = action {
                self.by_id.insert(request_id.clone(), pipeline.to_string());
            }
        }
    }

    pub fn pipeline_of(&self, request_id: &str) -> Option<&str> {
        self.by_id.get(request_id).map(String::as_str)
    }

    /// Drop every request with a `Finished` among `actions`. Call after the
    /// log records of the same batch are written.
    pub fn forget_finished(&mut self, actions: &[Action]) {
        for action in actions {
            if let Action::Finished { request_id, .. } = action {
                self.by_id.remove(request_id);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}
