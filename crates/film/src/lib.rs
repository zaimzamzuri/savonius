//! Cutting videos. A film says which parts of which files follow each other, what stands over them, and what is heard with
//! them. The files themselves are only ever read. People change a film in the window and models with a few words, and FFmpeg
//! makes a video of it in the end.

pub mod change;
pub mod cut;
pub mod ffmpeg;
pub mod lines;
pub mod loud;
pub mod run;
pub mod text;
pub mod time;

/// How files end that people put into a film. Others may work as well, as long as FFmpeg can read them.
pub const ENDINGS: [&str; 31] = [
    "mp4", "mov", "m4v", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "ogv", "png",
    "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "wma",
];

pub use change::{Wish, apply};
pub use cut::{Clip, Cut, File, Kind, Look, Place, Size, Sound, Subtitles, Title};
pub use lines::{Shown, Spoken, Word};
pub use time::Ms;
