use std::time::Duration;

use common::foundation::enums::Service;
use common::iam::IamCacheKey;
use common::iam::rpc::FindUserByToken;
use archipelago::rpc::answers;
use laravel::cache;

use crate::actions::issue_token::token_hash;
use crate::models::AccessToken;

#[answers(callers = [Service::Gateway.name()])]
pub async fn find_user_by_token(message: FindUserByToken) -> laravel::Result<Option<i64>> {
    let hash = token_hash(&message.token);
    let token = AccessToken::query()
        .filter(AccessToken::token_hash.eq(hash.clone()))
        .filter(AccessToken::expires_at.gt(laravel::now().timestamp()))
        .first()
        .await?;

    if let Some(token) = &token
        && let Err(error) = remember_for_gateway(&hash, token).await
    {
        tracing::warn!(%error, "gateway-cache didn't keep the answer; the gateway will ask iam again");
    }

    Ok(token.map(|token| token.user_id))
}

// The gateway reads the answer there next time, until the token ends.
async fn remember_for_gateway(hash: &str, token: &AccessToken) -> laravel::Result<()> {
    let left = token.expires_at.as_second() - laravel::now().timestamp().as_second();
    let Ok(left) = u64::try_from(left) else {
        return Ok(());
    };

    cache::store("gateway")?
        .put(IamCacheKey::token(hash).as_str(), token.user_id, Duration::from_secs(left))
        .await
}
