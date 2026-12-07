//! Checks that bytes are one network-form NBT compound, without building it.
use crate::Error;

const MAX_DEPTH: usize = 512;

struct Cursor<'a> {
    bytes: &'a [u8],
}

impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], Error> {
        let (head, rest) = self
            .bytes
            .split_at_checked(n)
            .ok_or_else(|| Error::new("truncated NBT"))?;
        self.bytes = rest;
        Ok(head)
    }

    fn u16(&mut self) -> Result<usize, Error> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()) as usize)
    }

    fn len(&mut self) -> Result<usize, Error> {
        let n = i32::from_be_bytes(self.take(4)?.try_into().unwrap());
        usize::try_from(n).map_err(|_| Error::new("negative NBT length"))
    }

    fn string(&mut self) -> Result<(), Error> {
        let n = self.u16()?;
        self.take(n).map(drop)
    }

    fn array(&mut self, width: usize) -> Result<(), Error> {
        let n = self.len()?;
        let bytes = n
            .checked_mul(width)
            .ok_or_else(|| Error::new("NBT array too long"))?;
        self.take(bytes).map(drop)
    }

    fn payload(&mut self, tag: u8, depth: usize) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Error::new("NBT nested too deep"));
        }
        match tag {
            1 => self.take(1).map(drop),
            2 => self.take(2).map(drop),
            3 | 5 => self.take(4).map(drop),
            4 | 6 => self.take(8).map(drop),
            7 => self.array(1),
            8 => self.string(),
            9 => {
                let item = self.take(1)?[0];
                let n = self.len()?;
                if item == 0 && n > 0 {
                    return Err(Error::new("NBT list of End"));
                }
                for _ in 0..n {
                    self.payload(item, depth + 1)?;
                }
                Ok(())
            }
            10 => loop {
                let tag = self.take(1)?[0];
                if tag == 0 {
                    return Ok(());
                }
                self.string()?;
                self.payload(tag, depth + 1)?;
            },
            11 => self.array(4),
            12 => self.array(8),
            _ => Err(Error::new(format!("unknown NBT tag {tag}"))),
        }
    }
}

/// Whether `bytes` are exactly one unnamed compound: tag type 10 and its payload.
pub(crate) fn check_compound(bytes: &[u8]) -> Result<(), Error> {
    let mut cursor = Cursor { bytes };
    if cursor.take(1)? != [10] {
        return Err(Error::new("block entity NBT is not a compound"));
    }
    cursor.payload(10, 0)?;
    if !cursor.bytes.is_empty() {
        return Err(Error::new("trailing bytes after block entity NBT"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compounds_pass_and_garbage_fails() {
        // {"a": 1b}
        let good = [10, 1, 0, 1, b'a', 1, 0];
        assert!(check_compound(&good).is_ok());
        assert!(check_compound(&good[..6]).is_err());
        assert!(check_compound(&[10, 0, 0]).is_err());
        assert!(check_compound(&[8, 0, 0]).is_err());
        assert!(check_compound(&[10, 13, 0]).is_err());
        let mut deep = vec![10];
        for _ in 0..600 {
            deep.extend([10, 0, 0]);
        }
        assert!(check_compound(&deep).is_err());
    }
}
