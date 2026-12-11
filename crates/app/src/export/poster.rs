//! One frame of a draft, to choose an addition's poster by eye (FR-U5).

use super::cut::is_inside_cut;
use crate::acquisition::Library;
use crate::error::AcquireError;
use crate::fetch::lock;
use dalsegno_io::ffmpeg::Ffmpeg;
use dalsegno_store::clips::ClipState;
use std::fs;
use tempfile::{Builder, NamedTempFile};
use tokio::task::spawn_blocking;

/// Where the frame comes from: one stored video fragment, and how far into it.
struct FrameSource {
    stream_id: i64,
    itag: u32,
    sq: u64,
    offset: f64,
}

fn frame_source(library: &Library, clip_id: i64, at: f64) -> Result<FrameSource, AcquireError> {
    let database = lock(&library.database)?;
    let clip = database
        .clip_status(clip_id)?
        .ok_or(AcquireError::NotFound("clip"))?;
    let (Some(start), Some(end), ClipState::Draft) = (clip.start, clip.end, clip.state) else {
        return Err(AcquireError::InvalidRequest("the clip has been exported"));
    };
    if !is_inside_cut(at, end - start) {
        return Err(AcquireError::InvalidRequest(
            "the frame lies outside the cut",
        ));
    }
    let row = database
        .stream(clip.stream_id)?
        .ok_or(AcquireError::NotFound("stream"))?;
    let itag = row
        .stream
        .video_itag
        .ok_or_else(|| AcquireError::NoVideo(row.stream.video_id.clone()))?;
    let time = start + at;
    let fragment = database
        .fragment_row_at_time(clip.stream_id, itag, time)?
        .filter(|fragment| time < fragment.stream_time + fragment.duration)
        .ok_or(AcquireError::NotFound("frame"))?;
    Ok(FrameSource {
        stream_id: clip.stream_id,
        itag,
        sq: fragment.sq,
        offset: time - fragment.stream_time,
    })
}

/// A temporary file of its own in `directory`, so requests for one clip never share files.
fn own_file(directory: &std::path::Path, suffix: &str) -> std::io::Result<NamedTempFile> {
    Builder::new()
        .prefix("poster-")
        .suffix(suffix)
        .tempfile_in(directory)
}

impl Library {
    /// Returns the frame `at` seconds into a draft as JPEG bytes. Only stored video is read, so
    /// nothing is fetched for it.
    pub async fn poster_frame(
        &self,
        tools: &Ffmpeg,
        clip_id: i64,
        at: f64,
    ) -> Result<Vec<u8>, AcquireError> {
        let source = frame_source(self, clip_id, at)?;
        let directory = self.clip_work(clip_id);
        let store = self.store.clone();
        let (fragment, poster) = spawn_blocking(move || -> std::io::Result<_> {
            fs::create_dir_all(&directory)?;
            let fragment = own_file(&directory, ".webm")?;
            let poster = own_file(&directory, ".jpg")?;
            let path = fragment.path().to_path_buf();
            store.concat(source.stream_id, source.itag, source.sq, source.sq, &path)?;
            Ok((fragment, poster))
        })
        .await
        .map_err(|_| AcquireError::Task)??;
        tools
            .extract_frame(fragment.path(), source.offset, poster.path())
            .await?;
        Ok(fs::read(poster.path())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poster_time_must_lie_inside_the_cut() {
        assert!(is_inside_cut(0.0, 6.0));
        assert!(is_inside_cut(5.9, 6.0));
        assert!(!is_inside_cut(6.0, 6.0));
        assert!(!is_inside_cut(-1.0, 6.0));
        assert!(!is_inside_cut(f64::NAN, 6.0));
    }
}
