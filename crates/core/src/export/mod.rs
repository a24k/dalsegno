//! What an export is called and carries. All pure.

mod assembly;
mod boundary;
mod info;
mod naming;
mod nfo;
mod sprite;

pub use assembly::{CutError, FragmentRange, Piece, check_air_time, plan_cut};
pub use boundary::{
    EndCandidate, EndEdge, Evidence, Interval, Keyframe, RefinedPeriod, StartCandidate,
    end_candidates, parse_black, parse_silence, refine_period, start_candidates,
};
pub use info::sanitise_info;
pub use naming::{
    DEFAULT_SUFFIX, DEFAULT_TEMPLATE, ExportKind, ExportName, LocalTime, NameError, NameParts,
    check_output_dir, check_template, given_name, render_name,
};
pub use nfo::{NfoParts, render_nfo};
pub use sprite::{SpriteLayout, sprite_layout};
