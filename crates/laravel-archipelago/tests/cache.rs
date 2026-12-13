mod common;

use archipelago::config::DistributedStore;
use archipelago::rpc;
use archipelago::testing;
use laravel::Application;
use laravel::cache;
use laravel::config::cache::StoreConfig;
use laravel::config::redis::ConnectionConfig;
use laravel::config::{Config, Env};
use laravel::redis::{self, Commands};
use laravel::time::ToSpan;
use uuid::Uuid;

use crate::common::{Grants, grants, service};

// the local Redis stands for the one every service sees
const SHARED: &str = "redis://127.0.0.1:6379/5";

fn on_the_distributed_cache(name: &str, prefix: &str) -> Application {
    let other = DistributedStore::new().connection("other").prefix(prefix);

    service(name)
        .with_env("CACHE_PREFIX", format!("{name}_cache_"))
        .with_env("DISTRIBUTED_CACHE_CONNECTION", "shared")
        .with_env("DISTRIBUTED_CACHE_PREFIX", prefix)
        .with_config(move |config: &mut Config, _env: &Env| {
            config.redis.add_connection("shared", ConnectionConfig::new(SHARED));
            config.redis.add_connection("other", ConnectionConfig::new(SHARED));
            config.cache.add_store("other", StoreConfig::custom("distributed").settings(other.clone()));
        })
        .create()
}

fn test_prefix() -> String {
    format!("laravel-archipelago-tests:{}:", Uuid::new_v4())
}

#[tokio::test]
async fn iam_forgets_the_permissions_analytics_keeps() -> laravel::Result<()> {
    let prefix = test_prefix();
    let analytics = on_the_distributed_cache("analytics", &prefix);
    let iam = on_the_distributed_cache("iam", &prefix);

    let (first, kept, sent_before) = analytics
        .scope(async || -> laravel::Result<_> {
            let calls = testing::rpc::fake().await;
            calls.answer::<Grants>(grants);
            let first = rpc::send(Grants { user_id: 42 }).remember("iam:grants:42", 7.days()).await?;
            rpc::send(Grants { user_id: 42 }).remember("iam:grants:42", 7.days()).await?;
            let kept: Option<String> = redis::connection("shared")?.get(format!("{prefix}iam:grants:42")).await?;

            Ok((first, kept, calls.sent().len()))
        })
        .await?;
    let forgotten = iam
        .scope(async || cache::store("distributed")?.forget("iam:grants:42").await)
        .await?;
    let sent_after = analytics
        .scope(async || -> laravel::Result<_> {
            let calls = testing::rpc::fake().await;
            calls.answer::<Grants>(grants);
            rpc::send(Grants { user_id: 42 }).remember("iam:grants:42", 7.days()).await?;
            cache::store("distributed")?.forget("iam:grants:42").await?;

            Ok(calls.sent().len())
        })
        .await?;

    assert_eq!(first, Some(vec!["analytics.signups.read".to_owned()]));
    assert_eq!(kept.as_deref(), Some(r#"["analytics.signups.read"]"#));
    assert_eq!(sent_before, 1, "the second read comes from the cache");
    assert!(forgotten, "iam found the key analytics wrote");
    assert_eq!(sent_after, 1, "once forgotten, iam is asked again");

    Ok(())
}

#[tokio::test]
async fn an_answer_kept_on_another_connection_is_forgotten_there() -> laravel::Result<()> {
    let prefix = test_prefix();
    let analytics = on_the_distributed_cache("analytics", &prefix);
    let iam = on_the_distributed_cache("iam", &prefix);

    analytics
        .scope(async || -> laravel::Result<()> {
            let calls = testing::rpc::fake().await;
            calls.answer::<Grants>(grants);
            rpc::send(Grants { user_id: 42 })
                .connection("other")
                .remember("iam:grants:42", 7.days())
                .await?;

            Ok(())
        })
        .await?;
    let forgotten = iam
        .scope(async || cache::store("other")?.forget("iam:grants:42").await)
        .await?;

    assert!(forgotten, "iam found, on the same connection, the key analytics wrote");

    Ok(())
}

#[tokio::test]
async fn no_answer_is_not_kept_and_an_unreadable_one_is_asked_again() -> laravel::Result<()> {
    let prefix = test_prefix();
    let analytics = on_the_distributed_cache("analytics", &prefix);

    let (unknown, answer, sent) = analytics
        .scope(async || -> laravel::Result<_> {
            let calls = testing::rpc::fake().await;
            calls.answer::<Grants>(grants);
            let unknown = rpc::send(Grants { user_id: 99 }).remember("iam:grants:99", 7.days()).await?;
            let unknown_kept = cache::store("distributed")?.has("iam:grants:99").await?;
            let () = redis::connection("shared")?
                .set(format!("{prefix}iam:grants:42"), r#"{"permissions":[]}"#)
                .await?;
            let answer = rpc::send(Grants { user_id: 42 }).remember("iam:grants:42", 7.days()).await?;
            cache::store("distributed")?.forget("iam:grants:42").await?;
            assert!(!unknown_kept, "no answer is kept");

            Ok((unknown, answer, calls.sent().len()))
        })
        .await?;

    assert_eq!(unknown, None);
    assert_eq!(answer, Some(vec!["analytics.signups.read".to_owned()]));
    assert_eq!(sent, 2);

    Ok(())
}

#[tokio::test]
async fn a_service_cannot_flush_the_distributed_cache() {
    let analytics = on_the_distributed_cache("analytics", "");

    let error = analytics
        .scope(async || cache::store("distributed")?.flush().await)
        .await
        .expect_err("the store refuses to be flushed");

    assert!(error.to_string().contains("can't be flushed"), "{error}");
}
