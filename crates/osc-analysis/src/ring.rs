//! Fixed-size circular sample history.

/// Keeps the most recent `capacity` samples.
#[derive(Debug, Clone)]
pub(crate) struct Ring {
    buf: Vec<f32>,
    /// Next write position.
    pos: usize,
}

impl Ring {
    pub(crate) fn new(capacity: usize) -> Ring {
        Ring {
            buf: vec![0.0; capacity.max(1)],
            pos: 0,
        }
    }

    pub(crate) fn push(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
    }

    /// Copy the newest `out.len()` samples, oldest first, into `out`.
    pub(crate) fn latest(&self, out: &mut [f32]) {
        let n = out.len();
        let cap = self.buf.len();
        assert!(n <= cap, "asked for {n} samples from a ring of {cap}");
        let start = (self.pos + cap - n) % cap;
        let first = (cap - start).min(n);
        out[..first].copy_from_slice(&self.buf[start..start + first]);
        out[first..].copy_from_slice(&self.buf[..n - first]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_wraps() {
        let mut r = Ring::new(5);
        for i in 0..8 {
            r.push(i as f32);
        }
        let mut out = [0.0; 4];
        r.latest(&mut out);
        assert_eq!(out, [4.0, 5.0, 6.0, 7.0]);
    }
}
