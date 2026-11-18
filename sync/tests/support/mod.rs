//! A server in memory for the round's tests, and faults injected at any operation, the server's or the store's.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ezber_core::Error;
use ezber_core::session::Session;
use ezber_core::store_event::EventWire;
use ezber_core::store_file::{FileKind, file_check};
use ezber_core::test_support::Mailbox;
use ezber_sync::{RemoteInfo, RemotePage, SyncError, SyncLocal, SyncRemote};

/// Where a fault is injected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaultAt {
    /// The operation with this index, counting every operation of the server's and of the store's from 0.
    Index(usize),
    /// The operation of this name that is the given one (from 0) of its name after the fault is set.
    Named(&'static str, usize),
}

#[derive(Default)]
struct FaultState {
    count: usize,
    at: Option<FaultAt>,
    /// Whether the operation takes effect before it fails, as a reply lost or a crash right after a commit.
    after: bool,
    hit: bool,
}

/// Counts operations, the server's and the store's together, and fails the one it is set to, once.
#[derive(Clone, Default)]
pub struct Faults(Rc<RefCell<FaultState>>);

impl Faults {
    pub fn set(&self, at: FaultAt, after: bool) {
        let mut state = self.0.borrow_mut();
        state.at = Some(at);
        state.after = after;
        state.hit = false;
    }

    pub fn clear(&self) {
        self.0.borrow_mut().at = None;
    }

    /// Whether the fault set has fired.
    pub fn hit(&self) -> bool {
        self.0.borrow().hit
    }

    pub fn count(&self) -> usize {
        self.0.borrow().count
    }

    /// Runs the operation `name`, failing it with `fail` if it is the one set.
    fn run<T, E>(
        &self,
        name: &'static str,
        operation: impl FnOnce() -> Result<T, E>,
        fail: impl FnOnce() -> E,
    ) -> Result<T, E> {
        let (fails, after) = {
            let mut state = self.0.borrow_mut();
            let index = state.count;
            state.count += 1;
            let fails = match &mut state.at {
                Some(FaultAt::Index(at)) => *at == index,
                Some(FaultAt::Named(at, 0)) => *at == name,
                Some(FaultAt::Named(at, nth)) => {
                    if *at == name {
                        *nth -= 1;
                    }
                    false
                }
                None => false,
            };
            if fails {
                state.at = None;
                state.hit = true;
            }
            (fails, state.after)
        };
        if !fails {
            return operation();
        }
        if after {
            operation()?;
        }
        Err(fail())
    }
}

fn remote_fault() -> SyncError {
    SyncError::Remote {
        detail: "test-fault".to_string(),
    }
}

/// A server in memory: the test mailbox, numbering events as they arrive, and files by kind and name, checked as a server checks them.
#[derive(Clone)]
pub struct MemoryRemote {
    pub mailbox: Mailbox,
    pub files: BTreeMap<(FileKind, String), Vec<u8>>,
    pub time_ms: i64,
    /// The most events it gives at once, whatever is asked.
    pub page_max: usize,
    /// How many files it has given.
    pub gets: usize,
    /// Whether it stands for a server reached in clear.
    pub unencrypted: bool,
    /// Whether it refuses every file put, as a proxy with a small body limit does.
    pub puts_refused: bool,
}

impl MemoryRemote {
    pub fn new(mailbox_id: &str, time_ms: i64) -> MemoryRemote {
        MemoryRemote {
            mailbox: Mailbox::new(mailbox_id),
            files: BTreeMap::new(),
            time_ms,
            page_max: usize::MAX,
            gets: 0,
            unencrypted: false,
            puts_refused: false,
        }
    }

    /// The event ids it holds, each once however often it was sent.
    pub fn event_ids(&self) -> Vec<String> {
        self.mailbox
            .after(0)
            .into_iter()
            .map(|(_, event)| event.event_id)
            .collect()
    }
}

/// The server, with faults injected into its operations.
pub struct RemoteFaulty<'a> {
    pub remote: &'a mut MemoryRemote,
    pub faults: Faults,
}

impl SyncRemote for RemoteFaulty<'_> {
    fn unencrypted(&self) -> bool {
        self.remote.unencrypted
    }

    fn info(&mut self) -> Result<RemoteInfo, SyncError> {
        let remote = &*self.remote;
        self.faults.run(
            "info",
            || {
                Ok(RemoteInfo {
                    mailbox_id: remote.mailbox.id.clone(),
                    time_ms: remote.time_ms,
                    through: remote.mailbox.count() as i64,
                })
            },
            remote_fault,
        )
    }

    fn events_after(&mut self, after: i64, limit: usize) -> Result<RemotePage, SyncError> {
        let remote = &*self.remote;
        self.faults.run(
            "events_after",
            || {
                let events: Vec<(i64, EventWire)> = remote
                    .mailbox
                    .after(after)
                    .into_iter()
                    .take(limit.min(remote.page_max))
                    .collect();
                Ok(RemotePage {
                    through: events.last().map_or(0, |(number, _)| *number),
                    events,
                    skipped: Vec::new(),
                })
            },
            remote_fault,
        )
    }

    fn events_append(&mut self, events: &[EventWire]) -> Result<(), SyncError> {
        let remote = &mut *self.remote;
        self.faults.run(
            "events_append",
            || {
                let held = remote.mailbox.after(0);
                for event in events {
                    if let Some((_, other)) = held
                        .iter()
                        .find(|(_, held)| held.event_id == event.event_id && held != event)
                    {
                        return Err(SyncError::Conflict {
                            event_id: other.event_id.clone(),
                        });
                    }
                }
                remote.mailbox.put(events);
                Ok(())
            },
            remote_fault,
        )
    }

    fn files_held(&mut self, kind: FileKind) -> Result<BTreeSet<String>, SyncError> {
        let remote = &*self.remote;
        self.faults.run(
            "files_held",
            || {
                Ok(remote
                    .files
                    .keys()
                    .filter(|(held, _)| *held == kind)
                    .map(|(_, name)| name.clone())
                    .collect())
            },
            remote_fault,
        )
    }

    fn file_get(&mut self, kind: FileKind, name: &str) -> Result<Vec<u8>, SyncError> {
        let remote = &mut *self.remote;
        self.faults.run(
            "file_get",
            || {
                let bytes = remote
                    .files
                    .get(&(kind, name.to_string()))
                    .cloned()
                    .ok_or_else(|| SyncError::FileAbsent {
                        kind,
                        name: name.to_string(),
                    })?;
                remote.gets += 1;
                Ok(bytes)
            },
            remote_fault,
        )
    }

    fn file_put(&mut self, kind: FileKind, name: &str, bytes: &[u8]) -> Result<(), SyncError> {
        let remote = &mut *self.remote;
        self.faults.run(
            "file_put",
            || {
                if remote.puts_refused {
                    return Err(SyncError::Refused {
                        detail: "test-refused: HTTP 413".to_string(),
                    });
                }
                file_check(kind, name, bytes).map_err(|detail| SyncError::Refused { detail })?;
                remote
                    .files
                    .entry((kind, name.to_string()))
                    .or_insert_with(|| bytes.to_vec());
                Ok(())
            },
            remote_fault,
        )
    }
}

/// The session, with faults injected into the round's local steps.
pub struct LocalFaulty<'a> {
    pub session: &'a mut Session,
    pub faults: Faults,
}

impl SyncLocal for LocalFaulty<'_> {
    fn with_session<T>(
        &mut self,
        step: impl FnOnce(&mut Session) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let session = &mut *self.session;
        self.faults.run(
            "local",
            || step(session),
            || Error::Internal("test-fault".to_string()),
        )
    }
}
