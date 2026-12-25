//! The smallest model files that read like real ones, for tests.

use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Sample {
    keys: Vec<(String, u32, Vec<u8>)>,
    /// Name and size in bytes.
    pub tensors: Vec<(String, u64)>,
}

/// An empty folder of its own.
pub fn folder() -> PathBuf {
    let out = std::env::temp_dir().join(domain::ids::new_id("sample"));
    std::fs::create_dir_all(&out).expect("the folder for passing files can be written");
    out
}

fn text(t: &str) -> Vec<u8> {
    [&(t.len() as u64).to_le_bytes()[..], t.as_bytes()].concat()
}

impl Sample {
    pub fn empty(architecture: &str) -> Self {
        Self { keys: vec![], tensors: vec![] }.text("general.architecture", architecture)
    }

    /// Two layers, a context of 4,096 tokens and 8 KB of weights.
    pub fn model(name: &str) -> Self {
        Self::empty("llama")
            .text("general.type", "model")
            .text("general.name", name)
            .text("general.license", "apache-2.0")
            .number("llama.block_count", 2)
            .number("llama.context_length", 4_096)
            .number("llama.embedding_length", 256)
            .number("llama.attention.head_count", 4)
            .tensor("token_embd.weight", 4_096)
            .tensor("blk.0.attn_q.weight", 2_048)
            .tensor("blk.1.attn_q.weight", 2_048)
    }

    fn key(mut self, name: &str, kind: u32, value: Vec<u8>) -> Self {
        self.keys.retain(|(n, ..)| n != name);
        self.keys.push((name.into(), kind, value));
        self
    }
    pub fn text(self, name: &str, value: &str) -> Self {
        self.key(name, 8, text(value))
    }
    pub fn number(self, name: &str, value: u32) -> Self {
        self.key(name, 4, value.to_le_bytes().to_vec())
    }
    fn list(self, name: &str, kind: u32, count: usize, values: Vec<u8>) -> Self {
        let head = [&kind.to_le_bytes()[..], &(count as u64).to_le_bytes()].concat();
        self.key(name, 9, [head, values].concat())
    }
    pub fn numbers(self, name: &str, values: &[u32]) -> Self {
        self.list(name, 4, values.len(), values.iter().flat_map(|n| n.to_le_bytes()).collect())
    }
    pub fn flags(self, name: &str, values: &[bool]) -> Self {
        self.list(name, 7, values.len(), values.iter().map(|b| u8::from(*b)).collect())
    }
    /// A list as long as the words a model knows.
    pub fn words(self, name: &str, count: usize) -> Self {
        self.list(name, 8, count, (0..count).flat_map(|n| text(&format!("word{n}"))).collect())
    }
    pub fn tags(self, name: &str, all: &[&str]) -> Self {
        self.list(name, 8, all.len(), all.iter().flat_map(|t| text(t)).collect())
    }
    pub fn tensor(mut self, name: &str, size: u64) -> Self {
        self.tensors.push((name.into(), size));
        self
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut out = b"GGUF".to_vec();
        out.extend(3u32.to_le_bytes());
        out.extend((self.tensors.len() as u64).to_le_bytes());
        out.extend((self.keys.len() as u64).to_le_bytes());
        for (name, kind, value) in &self.keys {
            out.extend(text(name));
            out.extend(kind.to_le_bytes());
            out.extend(value);
        }
        let mut at = 0u64;
        for (name, size) in &self.tensors {
            out.extend(text(name));
            out.extend(1u32.to_le_bytes());
            out.extend((size / 4).to_le_bytes());
            out.extend(0u32.to_le_bytes());
            out.extend(at.to_le_bytes());
            at += size;
        }
        out.resize(out.len().div_ceil(32) * 32, 0);
        out.resize(out.len() + at as usize, 0);
        out
    }

    pub fn write(&self, path: &Path) {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).expect("the folder for passing files can be written");
        }
        std::fs::write(path, self.bytes()).expect("the folder for passing files can be written");
    }
}
