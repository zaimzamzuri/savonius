//! Models that run on this computer: what the computer has, where the models come from, how each of them runs best, and the
//! program that runs them. Some answer, others listen, read aloud or find. Which of them answers a question is decided elsewhere;
//! this knows nothing about accounts and routes.

pub mod advice;
pub mod betelgeuse;
pub mod comfy;
pub mod fetch;
pub mod fit;
pub mod gguf;
pub mod huggingface;
pub mod library;
pub mod machine;
pub mod meaning;
pub mod media;
pub mod mlx;
pub mod openvino;
#[cfg(any(test, feature = "pretend"))]
#[doc(hidden)]
pub mod pretend;
pub mod program;
#[doc(hidden)]
pub mod sample;
pub mod server;
pub mod small;
pub mod speed;
pub mod strata;
pub mod tune;
pub mod tuning;
pub mod voice;
pub mod wav;
pub mod whole;

/// A size as Windows writes it: "7.2 GB", "610 MB".
pub fn size_words(bytes: u64) -> String {
    let gib = bytes as f64 / (1u64 << 30) as f64;
    let mib = bytes as f64 / (1u64 << 20) as f64;
    match gib {
        g if g >= 9.95 => format!("{g:.0} GB"),
        g if g >= 0.995 => format!("{g:.1} GB"),
        _ if mib >= 1.0 => format!("{mib:.0} MB"),
        _ => format!("{} KB", bytes.div_ceil(1024)),
    }
}

#[cfg(test)]
mod tests {
    use super::size_words;

    #[test]
    fn sizes_in_words() {
        for (bytes, words) in [
            (32_897_838_496, "31 GB"),
            (7_219_673_216, "6.7 GB"),
            (1 << 30, "1.0 GB"),
            (614_194_208, "586 MB"),
            (700, "1 KB"),
            (0, "0 KB"),
        ] {
            assert_eq!(size_words(bytes), words);
        }
    }
}
