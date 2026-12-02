//! A server in memory for the round's tests, below encryption, and faults injected at any operation, the server's or the store's.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use shuhari_core::Error;
use shuhari_core::session::Session;
use shuhari_sync::crypt::{MasterKey, blob_id};
use shuhari_sync::encrypted::EncryptedRemote;
use shuhari_sync::transport::{LinkSealed, RecordSealed, SyncTransport, TransportInfo};
use shuhari_sync::{SyncError, SyncLocal};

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

/// The account key the tests' devices share.
pub fn key_test() -> MasterKey {
    MasterKey::from_bytes([7; 32])
}

/// A server in memory, below encryption, as `shuhari-server` behaves: records numbered as they arrive, a record whose event id is held passed over whatever its bytes; blobs checked against their ids; a link put in place of any of its id.
#[derive(Clone)]
pub struct MemoryServer {
    pub mailbox_id: String,
    pub records: Vec<(i64, RecordSealed)>,
    pub blobs: BTreeMap<String, Vec<u8>>,
    pub links: BTreeMap<String, Vec<u8>>,
    /// The key-check value it gives, the tests' account's unless set otherwise.
    pub key_check: Vec<u8>,
    pub time_ms: i64,
    /// The most records it gives at once, whatever is asked.
    pub page_max: usize,
    /// How many blobs it has given.
    pub gets: usize,
    /// Whether it stands for a server reached in clear.
    pub unencrypted: bool,
    /// Whether it refuses every blob put, as a proxy with a small body limit does.
    pub puts_refused: bool,
    /// The length of the body of each append, as the HTTP client would send it.
    pub append_bodies: Vec<usize>,
}

impl MemoryServer {
    pub fn new(mailbox_id: &str, time_ms: i64) -> MemoryServer {
        MemoryServer {
            mailbox_id: mailbox_id.to_string(),
            records: Vec::new(),
            blobs: BTreeMap::new(),
            links: BTreeMap::new(),
            key_check: key_test().keys().check.to_vec(),
            time_ms,
            page_max: usize::MAX,
            gets: 0,
            unencrypted: false,
            puts_refused: false,
            append_bodies: Vec::new(),
        }
    }

    /// The event ids it holds, in arrival order.
    pub fn event_ids(&self) -> Vec<String> {
        self.records
            .iter()
            .map(|(_, record)| record.event_id.clone())
            .collect()
    }

    pub fn count(&self) -> usize {
        self.records.len()
    }

    /// Appends a record as the server would, whoever sealed it.
    pub fn record_put(&mut self, record: RecordSealed) {
        if self
            .records
            .iter()
            .any(|(_, held)| held.event_id == record.event_id)
        {
            return;
        }
        let number = self.records.len() as i64 + 1;
        self.records.push((number, record));
    }
}

/// The server, with faults injected into its operations.
pub struct TransportFaulty<'a> {
    pub server: &'a mut MemoryServer,
    pub faults: Faults,
}

impl SyncTransport for TransportFaulty<'_> {
    fn unencrypted(&self) -> bool {
        self.server.unencrypted
    }

    fn info(&mut self) -> Result<TransportInfo, SyncError> {
        let server = &*self.server;
        self.faults.run(
            "info",
            || {
                Ok(TransportInfo {
                    mailbox_id: server.mailbox_id.clone(),
                    time_ms: server.time_ms,
                    through: server.records.len() as i64,
                    key_check: server.key_check.clone(),
                })
            },
            remote_fault,
        )
    }

    fn records_after(
        &mut self,
        after: i64,
        limit: usize,
    ) -> Result<Vec<(i64, RecordSealed)>, SyncError> {
        let server = &*self.server;
        self.faults.run(
            "records_after",
            || {
                Ok(server
                    .records
                    .iter()
                    .filter(|(number, _)| *number > after)
                    .take(limit.min(server.page_max))
                    .cloned()
                    .collect())
            },
            remote_fault,
        )
    }

    fn records_append(
        &mut self,
        mailbox_id: &str,
        records: &[RecordSealed],
    ) -> Result<(), SyncError> {
        let server = &mut *self.server;
        self.faults.run(
            "records_append",
            || {
                if mailbox_id != server.mailbox_id {
                    return Err(SyncError::MailboxChanged);
                }
                server
                    .append_bodies
                    .push(shuhari_sync::protocol::protocol_records_body_len(records));
                for record in records {
                    server.record_put(record.clone());
                }
                Ok(())
            },
            remote_fault,
        )
    }

    fn blobs_held(&mut self, ids: &[String]) -> Result<BTreeSet<String>, SyncError> {
        let server = &*self.server;
        self.faults.run(
            "blobs_held",
            || {
                Ok(ids
                    .iter()
                    .filter(|id| server.blobs.contains_key(*id))
                    .cloned()
                    .collect())
            },
            remote_fault,
        )
    }

    fn blob_get(&mut self, id: &str) -> Result<Option<Vec<u8>>, SyncError> {
        let server = &mut *self.server;
        self.faults.run(
            "blob_get",
            || {
                let blob = server.blobs.get(id).cloned();
                if blob.is_some() {
                    server.gets += 1;
                }
                Ok(blob)
            },
            remote_fault,
        )
    }

    fn blob_put(&mut self, id: &str, sealed: &[u8]) -> Result<(), SyncError> {
        let server = &mut *self.server;
        self.faults.run(
            "blob_put",
            || {
                if server.puts_refused {
                    return Err(SyncError::Refused {
                        detail: "test-refused: HTTP 413".to_string(),
                    });
                }
                if blob_id(sealed) != id {
                    return Err(SyncError::Refused {
                        detail: "test-refused: not the blob its id names".to_string(),
                    });
                }
                server
                    .blobs
                    .entry(id.to_string())
                    .or_insert_with(|| sealed.to_vec());
                Ok(())
            },
            remote_fault,
        )
    }

    fn links(&mut self) -> Result<Vec<LinkSealed>, SyncError> {
        let server = &*self.server;
        self.faults.run(
            "links",
            || {
                Ok(server
                    .links
                    .iter()
                    .map(|(id, sealed)| LinkSealed {
                        id: id.clone(),
                        sealed: sealed.clone(),
                    })
                    .collect())
            },
            remote_fault,
        )
    }

    fn link_put(&mut self, mailbox_id: &str, link: &LinkSealed) -> Result<(), SyncError> {
        let server = &mut *self.server;
        self.faults.run(
            "link_put",
            || {
                if mailbox_id != server.mailbox_id {
                    return Err(SyncError::MailboxChanged);
                }
                server.links.insert(link.id.clone(), link.sealed.clone());
                Ok(())
            },
            remote_fault,
        )
    }
}

/// The server as a round uses it, with the tests' account key and faults injected into its transport: a new one for each round, as a device makes one for each.
pub fn remote<'a>(
    server: &'a mut MemoryServer,
    faults: &Faults,
) -> EncryptedRemote<TransportFaulty<'a>> {
    EncryptedRemote::new(
        TransportFaulty {
            server,
            faults: faults.clone(),
        },
        &key_test(),
    )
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
