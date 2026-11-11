//! The seams through which the outside world reaches the core: time and randomness.

/// A point in time as the user's device saw it: Unix milliseconds and the local offset from UTC then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub time_ms: i64,
    pub utc_offset_minutes: i32,
}

pub trait Clock: Send {
    fn now(&mut self) -> Moment;
}

pub trait Random: Send {
    fn bytes_16(&mut self) -> [u8; 16];
}

/// A random 128-bit identifier as UUID text (version 4 layout, so the text is a well-formed UUID).
pub(crate) fn random_id(random: &mut dyn Random) -> String {
    uuid::Builder::from_random_bytes(random.bytes_16())
        .into_uuid()
        .to_string()
}
