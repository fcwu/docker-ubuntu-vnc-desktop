//! Split ffmpeg's H.264 Annex B stream into access units. libx264 writes an
//! access unit delimiter (`aud=1`) in front of every picture.

/// Collects bytes and hands out complete access units.
#[derive(Default)]
pub struct Splitter {
    buf: Vec<u8>,
}

impl Splitter {
    /// Add `bytes` and return the access units they completed.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        // Search only the new bytes, plus 4 that may hold a split start code.
        let from = self.buf.len().saturating_sub(4);
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut search = from;
        while let Some((cut, at)) = find_aud(&self.buf, search) {
            if cut == 0 {
                // The delimiter that opens the unit being collected.
                search = at + 1;
                continue;
            }
            out.push(self.buf.drain(..cut).collect());
            search = 0;
        }
        out
    }

    /// Whether `au` holds an IDR picture.
    pub fn is_keyframe(au: &[u8]) -> bool {
        nal_types(au).any(|t| t == 5)
    }
}

/// The next access unit delimiter whose 3-byte start code begins at or
/// after `from`: where to cut (before the leading zero of a 4-byte start
/// code) and where the 3-byte start code begins.
fn find_aud(buf: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut i = from;
    while i + 3 < buf.len() {
        if buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 1 && buf[i + 3] & 0x1f == 9 {
            let cut = if i > 0 && buf[i - 1] == 0 { i - 1 } else { i };
            return Some((cut, i));
        }
        i += 1;
    }
    None
}

/// NAL unit types in an Annex B buffer.
fn nal_types(buf: &[u8]) -> impl Iterator<Item = u8> + '_ {
    buf.windows(4)
        .filter(|w| w[0] == 0 && w[1] == 0 && w[2] == 1)
        .map(|w| w[3] & 0x1f)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUD: [u8; 6] = [0, 0, 0, 1, 0x09, 0xf0];

    fn au(nal_type: u8, len: usize) -> Vec<u8> {
        let mut v = AUD.to_vec();
        v.extend([0, 0, 0, 1, 0x60 | nal_type]);
        v.extend(std::iter::repeat_n(0xab, len));
        v
    }

    #[test]
    fn splits_on_delimiters() {
        let (a, b, c) = (au(5, 10), au(1, 7), au(1, 3));
        let mut s = Splitter::default();
        let mut stream = a.clone();
        stream.extend(&b);
        stream.extend(&c);
        // The last unit is complete only when the next delimiter arrives.
        assert_eq!(s.push(&stream), vec![a, b]);
        assert_eq!(s.push(&AUD), vec![c]);
    }

    #[test]
    fn delimiter_split_across_reads() {
        let (a, b) = (au(5, 4), au(1, 4));
        let mut stream = a.clone();
        stream.extend(&b);
        stream.extend(AUD);
        let mut s = Splitter::default();
        let mut out = Vec::new();
        for chunk in stream.chunks(3) {
            out.extend(s.push(chunk));
        }
        assert_eq!(out, vec![a, b]);
    }

    #[test]
    fn three_byte_start_codes() {
        let a = [&[0u8, 0, 1, 0x09, 0xf0][..], &[0, 0, 1, 0x65, 1, 2]].concat();
        let mut s = Splitter::default();
        assert_eq!(s.push(&[&a[..], &[0, 0, 1, 0x09, 0xf0]].concat()), vec![a]);
    }

    #[test]
    fn keyframes() {
        assert!(Splitter::is_keyframe(&au(5, 4)));
        assert!(!Splitter::is_keyframe(&au(1, 4)));
        // SPS and PPS before the IDR slice
        let mut k = AUD.to_vec();
        k.extend([0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 1, 0x65, 3]);
        assert!(Splitter::is_keyframe(&k));
    }
}
