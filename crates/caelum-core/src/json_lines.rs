use std::{io::Write, process::ChildStdin};

use serde_json::Value;

use crate::blocking_actor::BlockingActor;

#[derive(Clone)]
pub(crate) struct JsonLines(BlockingActor<Option<ChildStdin>>);

impl JsonLines {
    pub(crate) fn new(stdin: ChildStdin) -> Self {
        Self(BlockingActor::spawn("caelum-json-writer", Some(stdin)))
    }

    /// Send EOF even when the reader or an approval callback still owns a clone.
    /// Never block shutdown behind a full pipe.
    pub(crate) fn close(&self) {
        self.0.try_post(|stdin| drop(stdin.take()));
    }

    pub(crate) fn send(&self, value: &Value) -> Result<(), String> {
        let mut line = serde_json::to_vec(value).map_err(|error| error.to_string())?;
        line.push(b'\n');
        self.0
            .call(move |stdin| {
                let stdin = stdin.as_mut().ok_or(std::io::ErrorKind::BrokenPipe)?;
                stdin.write_all(&line)?;
                stdin.flush()
            })
            .ok_or("Provider input writer has stopped.")?
            .map_err(|error| error.to_string())
    }
}
