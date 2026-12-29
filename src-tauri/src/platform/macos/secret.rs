//! 密钥存在登录钥匙串里，不落进配置文件。

use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

const SERVICE: &str = "com.pastelingo.app";
/// errSecItemNotFound
const NOT_FOUND: i32 = -25300;

pub fn get(name: &str) -> anyhow::Result<Option<String>> {
    match get_generic_password(SERVICE, name) {
        Ok(bytes) => Ok(Some(String::from_utf8(bytes)?)),
        Err(err) if err.code() == NOT_FOUND => Ok(None),
        Err(err) => Err(err.into()),
    }
}

pub fn set(name: &str, value: Option<&str>) -> anyhow::Result<()> {
    match value {
        Some(value) => set_generic_password(SERVICE, name, value.as_bytes())?,
        None => match delete_generic_password(SERVICE, name) {
            Err(err) if err.code() != NOT_FOUND => return Err(err.into()),
            _ => {}
        },
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 会写真实钥匙串（用完即删），默认不跑：`cargo test -- --ignored keychain`
    #[test]
    #[ignore = "touches the real keychain"]
    fn keychain_round_trip() {
        let name = format!("test-{}", std::process::id());
        assert_eq!(get(&name).unwrap(), None);
        set(&name, Some("a")).unwrap();
        set(&name, Some("b")).unwrap();
        assert_eq!(get(&name).unwrap().as_deref(), Some("b"));
        set(&name, None).unwrap();
        set(&name, None).unwrap();
        assert_eq!(get(&name).unwrap(), None);
    }
}
