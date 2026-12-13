use archipelago::rpc;
use laravel::time::ToSpan;

use crate::iam::IamCacheKey;
use crate::iam::rpc::Grants;

pub struct IamClient;

impl IamClient {
    pub async fn grants(user_id: i64) -> laravel::Result<Vec<String>> {
        let grants = rpc::send(Grants { user_id })
            .remember(IamCacheKey::grants(user_id).as_str(), 7.days())
            .await?;

        Ok(grants.unwrap_or_default())
    }

    pub async fn has_permission(user_id: i64, permission: &str) -> laravel::Result<bool> {
        Ok(Self::grants(user_id).await?.iter().any(|granted| granted == permission))
    }
}
