use std::fmt::Display;

const COMMIT: &str = "d39f8946b03dd0a544263b80e981093441acbe01";

pub struct Swift {
    answers: Vec<u8>,
    place: usize,
}

impl Swift {
    pub fn new(recording: &[u8], seeds: &[u64]) -> Self {
        let source = format!("{COMMIT} {seeds:?}\n");
        let rest = recording.strip_prefix(source.as_bytes()).expect("the Swift commit and the seeds");
        let (size, packed) = rest.split_first_chunk::<4>().expect("a size");
        let size = u32::from_le_bytes(*size) as usize;
        assert!(size <= 4 << 20, "{size} bytes");
        Self { answers: loom_wire_bytes::inflate_zlib(packed, size).expect("a recording"), place: 0 }
    }

    fn take(&mut self, count: usize) -> &[u8] {
        self.place += count;
        &self.answers[self.place - count..self.place]
    }

    fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().expect("a word"))
    }

    pub fn check(&mut self, name: impl Display, rust: &[u8]) {
        let size = self.word();
        if size == u32::MAX {
            assert_eq!(loom_wire_bytes::crc32(rust), self.word(), "{name}: checksum of {} bytes", rust.len());
            return;
        }
        let swift = self.take(size as usize);
        assert_eq!(rust.len(), swift.len(), "{name}: bytes");
        if let Some(i) = rust.iter().zip(swift).position(|(a, b)| a != b) {
            let near = i / 4 * 4..rust.len().min(i / 4 * 4 + 4);
            panic!("{name}: byte {i}, Rust {:?}, Swift {:?}", &rust[near.clone()], &swift[near]);
        }
    }

    pub fn finish(self) {
        assert_eq!(self.place, self.answers.len(), "answers that no case asked for");
    }
}
