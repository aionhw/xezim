//! A PNG writer for screenshots: no compression (stored blocks), so no dependency.
//! A window is a few megabytes this way, which is fine for a one-off file.

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend((body.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend(kind);
    out.extend(body);
    let crc = crc32(&out[from..]);
    out.extend(crc.to_be_bytes());
}

/// `rgba` is `w * h * 4` bytes, top row first.
pub fn encode(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), w * h * 4);
    let mut raw = Vec::with_capacity(h * (w * 4 + 1));
    for row in rgba.chunks(w * 4) {
        raw.push(0); // filter: none
        raw.extend(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (k, b) in blocks.iter().enumerate() {
        z.push((k + 1 == blocks.len()) as u8);
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(*b);
    }
    let (mut a, mut s) = (1u32, 0u32);
    for &b in &raw {
        a = (a + b as u32) % 65521;
        s = (s + a) % 65521;
    }
    z.extend(((s << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend((w as u32).to_be_bytes());
    head.extend((h as u32).to_be_bytes());
    head.extend([8, 6, 0, 0, 0]); // 8 bits, RGBA
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read it back the way a decoder does: chunk by chunk with every CRC checked, then
    /// the stored blocks and the Adler sum, and compare the pixels.
    #[test]
    fn a_png_reads_back_to_the_same_pixels() {
        let (w, h) = (300, 120); // more than one 64 KiB block
        let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8).collect();
        let png = encode(w, h, &px);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let (mut at, mut idat, mut kinds) = (8, vec![], vec![]);
        while at < png.len() {
            let n = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
            let body = &png[at + 4..at + 8 + n];
            let crc = u32::from_be_bytes(png[at + 8 + n..at + 12 + n].try_into().unwrap());
            assert_eq!(crc, crc32(body), "chunk crc");
            kinds.push(String::from_utf8_lossy(&body[..4]).into_owned());
            if &body[..4] == b"IDAT" {
                idat.extend(&body[4..]);
            }
            at += 12 + n;
        }
        assert_eq!(kinds, ["IHDR", "IDAT", "IEND"]);
        let mut raw = vec![];
        let mut p = 2;
        loop {
            let last = idat[p] == 1;
            let n = u16::from_le_bytes([idat[p + 1], idat[p + 2]]) as usize;
            assert_eq!(u16::from_le_bytes([idat[p + 3], idat[p + 4]]), !(n as u16));
            raw.extend(&idat[p + 5..p + 5 + n]);
            p += 5 + n;
            if last {
                break;
            }
        }
        let (mut a, mut s) = (1u32, 0u32);
        for &b in &raw {
            a = (a + b as u32) % 65521;
            s = (s + a) % 65521;
        }
        assert_eq!(idat[p..], ((s << 16) | a).to_be_bytes());
        let rows: Vec<u8> = raw
            .chunks(w * 4 + 1)
            .flat_map(|r| r[1..].to_vec())
            .collect();
        assert_eq!(rows, px);
    }

    #[test]
    fn crc_of_a_known_string() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
