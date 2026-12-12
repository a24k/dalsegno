//! Errors of the acquisition use cases. Messages are safe to log and show.

use crate::export::RECORDING_RESERVE_BYTES;
use dalsegno_core::export::{CutError, NameError};
use dalsegno_core::stream::IpFamily;
use dalsegno_io::http::TransportError;
use dalsegno_io::plex::PlexError;
use dalsegno_io::tools::ToolError;
use dalsegno_io::transfer::TransferError;
use dalsegno_store::database::StoreError;
use std::io;
use std::path::PathBuf;

/// Why an acquisition use case stopped.
#[derive(Debug, thiserror::Error)]
pub enum AcquireError {
    /// The stream is gone. This concerns only this stream (D-26).
    #[error("stream unavailable: {0}")]
    Unavailable(String),
    /// Every family the policy allows has failed.
    #[error("no usable IP family left, last tried {0}")]
    FamilyExhausted(IpFamily),
    /// yt-dlp kept failing.
    #[error("URL resolution failed, yt-dlp may need updating: {0}")]
    Resolve(String),
    /// The request itself makes no sense.
    #[error("invalid request: {0}")]
    InvalidRequest(&'static str),
    /// The origin did not report its head.
    #[error("the origin did not report a head sequence number")]
    NoHead,
    /// The data directory cannot be created or written, usually because of its owner.
    #[error(
        "the data directory {} is not writable: {source}; check the owner of the volume, or the user the service runs as",
        path.display()
    )]
    DataDirectory { path: PathBuf, source: io::Error },
    /// The disk refused a write.
    #[error("fragment storage failed: {0}")]
    Store(#[from] io::Error),
    /// The database refused an operation.
    #[error("{0}")]
    Database(#[from] StoreError),
    /// The stream has not been added yet.
    #[error("stream {0} is not registered, run add first")]
    NotRegistered(String),
    /// An envelope could not be built or read.
    #[error("envelope: {0}")]
    Envelope(String),
    /// The probe found no usable audio, with why each format failed.
    #[error("no audio format passed its checks: {0}")]
    NoAudio(String),
    /// The HTTP client failed outside a fragment request.
    #[error("HTTP client failed: {0}")]
    Transport(#[from] TransportError),
    /// An external tool failed.
    #[error("{0}")]
    Tool(#[from] ToolError),
    /// A cut cannot go ahead.
    #[error("{0}")]
    Cut(#[from] CutError),
    /// An output name is unusable.
    #[error("{0}")]
    Name(#[from] NameError),
    /// The finished folder could not reach the library.
    #[error("{0}")]
    Transfer(#[from] TransferError),
    /// Plex could not be asked.
    #[error("{0}")]
    Plex(#[from] PlexError),
    /// The stream has no program, which holds its naming.
    #[error("stream {0} has no program, run program first")]
    NoProgram(String),
    /// The stream has no video format.
    #[error("stream {0} has no video format")]
    NoVideo(String),
    /// Fragments a cut needs have left the DVR.
    #[error("{0} fragments of this range have left the DVR")]
    LeftDvr(usize),
    /// A range did not arrive whole.
    #[error("{0} fragments of this range could not be fetched")]
    RangeIncomplete(usize),
    /// A clip of this name exists with other boundaries, and is not replaced.
    #[error("a clip named {0} already exists with other boundaries")]
    NameTaken(String),
    /// The thing asked for does not exist.
    #[error("there is no such {0}")]
    NotFound(&'static str),
    /// No clip has this ID.
    #[error("there is no clip {0}")]
    NoClip(i64),
    /// A finished file failed its checks, so it goes no further.
    #[error("the finished file failed verification: {0}")]
    Verification(String),
    /// The disk lacks the room an export needs, with the reserve kept free for recording.
    #[error(
        "the export needs about {} with {} kept free for recording, but only {} is free",
        gib(*needed), gib(RECORDING_RESERVE_BYTES), gib(*free)
    )]
    NoSpace { needed: u64, free: u64 },
    /// The disk fell under the reserve kept free for recording while an export ran.
    #[error(
        "the export stopped, as the disk fell under the {} kept free for recording ({} free)",
        gib(RECORDING_RESERVE_BYTES), gib(*free)
    )]
    SpaceRanOut { free: u64 },
    /// A background task ended abnormally.
    #[error("a background task stopped unexpectedly")]
    Task,
}

const BYTES_PER_GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// A size in GiB to one decimal.
fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / BYTES_PER_GIB)
}
