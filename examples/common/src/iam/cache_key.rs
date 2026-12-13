pub struct IamCacheKey(String);

impl IamCacheKey {
    pub fn grants(user_id: i64) -> Self {
        Self(format!("iam:grants:{user_id}"))
    }

    pub fn token(hash: &str) -> Self {
        Self(format!("iam:token:{hash}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
