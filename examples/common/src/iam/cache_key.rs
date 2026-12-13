pub struct IamCacheKey(String);

impl IamCacheKey {
    pub fn grants(user_id: i64) -> Self {
        Self(format!("iam:grants:{user_id}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
