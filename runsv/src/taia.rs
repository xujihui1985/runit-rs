use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TAI_EPOCH_OFFSET: u64 = 4_611_686_018_427_387_914;

#[derive(Clone, Copy, Debug)]
pub struct Taia {
    pub seconds: u64,
    pub nano: u32,
    pub atto: u32,
}

impl Taia {
    pub fn now() -> Self {
        let duration = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_else(|_| Duration::from_secs(0));
        Self {
            seconds: TAI_EPOCH_OFFSET + duration.as_secs(),
            nano: duration.subsec_nanos(),
            atto: 0,
        }
    }

    pub fn pack(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        write_u64_be(&mut out[0..8], self.seconds);
        write_u32_be(&mut out[8..12], self.nano);
        write_u32_be(&mut out[12..16], self.atto);
        out
    }
}

fn write_u64_be(buf: &mut [u8], value: u64) {
    for (idx, byte) in buf.iter_mut().enumerate() {
        let shift = 8 * (7 - idx);
        *byte = ((value >> shift) & 0xff) as u8;
    }
}

fn write_u32_be(buf: &mut [u8], value: u32) {
    for (idx, byte) in buf.iter_mut().enumerate() {
        let shift = 8 * (3 - idx);
        *byte = ((value >> shift) & 0xff) as u8;
    }
}
