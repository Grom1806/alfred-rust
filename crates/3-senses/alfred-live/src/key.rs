/// Устойчивый короткий адрес узла: свёртка `RuntimeId` из UI Automation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeKey(pub u64);

impl NodeKey {
    /// FNV-1a по частям идентификатора: без выделений памяти, без зависимостей.
    #[must_use]
    pub fn from_runtime_id(id: &[i32]) -> Self {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for part in id {
            for b in part.to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        Self(h)
    }
}

#[cfg(test)]
mod tests {
    use super::NodeKey;

    #[test]
    fn same_id_same_key_other_id_other_key() {
        let a = NodeKey::from_runtime_id(&[42, 7, 1]);
        assert_eq!(a, NodeKey::from_runtime_id(&[42, 7, 1]));
        assert_ne!(a, NodeKey::from_runtime_id(&[42, 7, 2]));
    }
}
