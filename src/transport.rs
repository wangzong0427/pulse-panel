use crate::protocol::{CHUNK, H, LEN, W, frame, trigger};
use std::io::{self, Write};

pub trait Panel: Write {
    fn present(&mut self, command: [u8; 8]) -> io::Result<()>;
}

#[derive(Default)]
pub struct Stream {
    pixels: Vec<u8>,
    packet: Vec<u8>,
    sent: u64,
}

impl Stream {
    pub fn submit(&mut self, panel: &mut impl Panel, landscape: &[u8]) -> io::Result<()> {
        if landscape.len() != W * H * 3 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.pixels.resize(W * H * 3, 0);
        self.packet.resize(LEN, 0);
        for (i, dst) in self.pixels.chunks_exact_mut(3).enumerate() {
            let src = ((W - 1 - i % W) * H + i / W) * 3;
            dst.copy_from_slice(&landscape[src..src + 3]);
        }
        frame(&self.pixels, &mut self.packet).map_err(io::Error::other)?;
        for chunk in self.packet.chunks(CHUNK) {
            panel.write_all(chunk)?;
        }
        panel.flush()?;
        panel.present(trigger(self.sent))?;
        self.sent = self.sent.wrapping_add(1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Stub {
        bytes: Vec<u8>,
        ids: Vec<u8>,
    }
    impl Write for Stub {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.bytes.write(&b[..b.len().min(4096)])
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Panel for Stub {
        fn present(&mut self, c: [u8; 8]) -> io::Result<()> {
            self.ids.push(c[2]);
            Ok(())
        }
    }
    #[test]
    fn rotation_and_short_writes() {
        let mut s = Stream::default();
        let mut p = Stub::default();
        let mut b = vec![0; W * H * 3];
        b[..3].copy_from_slice(&[1, 2, 255]);
        assert!(s.submit(&mut p, &[]).is_err());
        for _ in 0..2 {
            s.submit(&mut p, &b).unwrap();
        }
        assert_eq!(p.ids, [1, 0]);
        assert_eq!(p.bytes.len(), LEN * 2);
        let i = 8 + (W - 1) * 3;
        assert_eq!(&p.bytes[i..i + 3], &[1, 2, 254]);
    }
}
