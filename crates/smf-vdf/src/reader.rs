use crate::VdfError;

pub(crate) struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, count: usize) -> Result<&'a [u8], VdfError> {
        let (bytes, rest) = self.0.split_at_checked(count).ok_or(VdfError::Truncated)?;
        self.0 = rest;
        Ok(bytes)
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], VdfError> {
        self.take(N)?.try_into().map_err(|_| VdfError::Truncated)
    }

    pub fn u32(&mut self) -> Result<u32, VdfError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub fn c_string(&mut self) -> Result<&'a [u8], VdfError> {
        let len = self
            .0
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(VdfError::Truncated)?;
        Ok(&self.take(len + 1)?[..len])
    }

    pub fn finish(self) -> Result<(), VdfError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(VdfError::TrailingBytes(self.0.len()))
        }
    }
}
