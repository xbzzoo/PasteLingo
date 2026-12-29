//! 内容哈希，去重用。

/// 带上类型再算：内容相同但类型不同的不算重复。
pub fn content(kind: &str, data: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(kind.as_bytes());
    hasher.update(b":");
    hasher.update(data);
    hasher.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_kind_scoped() {
        assert_eq!(content("text", b"a"), content("text", b"a"));
        assert_ne!(content("text", b"a"), content("files", b"a"));
    }
}
