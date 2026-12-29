//! The stores of `__SCION_APP_NAME__` on this device: they implement the ports of `app-core`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::cell::Cell;
use std::path::PathBuf;

use app_core::{CounterStore, StoreError};
use domain::Counter;
use scion::storage::{self, Loaded, SaveFile};

const KEY: &str = "__SCION_APP_NAME__.counter";
/// Where the version is, and the version. Raise it when an older app's counter can no longer be read.
const VERSION_KEY: &str = "__SCION_APP_NAME__.counter.version";
const VERSION: u32 = 1;

/// Keeps the counter in the app's own storage.
pub struct DeviceCounterStore {
    file: SaveFile,
}

impl DeviceCounterStore {
    /// The storage of this app.
    #[must_use]
    pub fn open() -> Self {
        Self::open_in(storage::app_data_path(""))
    }

    /// Storage in `directory`, for tests.
    #[must_use]
    pub fn open_in(directory: impl Into<PathBuf>) -> Self {
        Self {
            file: SaveFile::new(directory, KEY, VERSION_KEY, VERSION),
        }
    }
}

impl CounterStore for DeviceCounterStore {
    fn load(&self) -> Result<Counter, StoreError> {
        match self.file.load::<u32>() {
            Loaded::Missing => Ok(Counter::default()),
            Loaded::Found(taps) => Counter::at(taps).map_err(|why| StoreError::Unreadable(why.to_string())),
            Loaded::Unusable(fault) => {
                // A copy of what could not be read is kept, so the counter can start again. Without a
                // copy this writes nothing.
                let _ = self.file.save(&Counter::default().taps());
                Err(StoreError::Unreadable(fault.to_string()))
            }
        }
    }

    fn save(&self, counter: Counter) -> Result<(), StoreError> {
        self.file
            .save(&counter.taps())
            .map_err(|why| StoreError::Unwritable(why.to_string()))
    }
}

/// Keeps the counter for as long as the app runs.
#[derive(Default)]
pub struct MemoryCounterStore {
    counter: Cell<Counter>,
}

impl CounterStore for MemoryCounterStore {
    fn load(&self) -> Result<Counter, StoreError> {
        Ok(self.counter.get())
    }

    fn save(&self, counter: Counter) -> Result<(), StoreError> {
        self.counter.set(counter);
        Ok(())
    }
}
