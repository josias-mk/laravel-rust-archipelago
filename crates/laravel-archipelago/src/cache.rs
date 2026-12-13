use std::sync::LazyLock;
use std::time::Duration;

use laravel::cache::{Repository, Store};
use laravel::config::cache::StoreConfig;
use laravel::config::{DriverSettings, Env};
use laravel::redis::client::{ExistenceCheck, Script, SetExpiry, SetOptions};
use laravel::redis::{self, Commands, Connection};

use crate::__private::redis_milliseconds as milliseconds;

pub(crate) const DRIVER: &str = "distributed";

#[derive(Debug, Clone)]
pub struct DistributedStore {
    pub connection: String,
    pub prefix: String,
}

impl DistributedStore {
    #[must_use]
    pub fn new() -> Self {
        Self {
            connection: "default".to_owned(),
            prefix: String::new(),
        }
    }

    #[must_use]
    pub fn from_env(env: &Env) -> Self {
        let store = Self::new();

        Self {
            connection: env.get("DISTRIBUTED_CACHE_CONNECTION").unwrap_or(store.connection),
            prefix: env.get("DISTRIBUTED_CACHE_PREFIX").unwrap_or(store.prefix),
        }
    }

    #[must_use]
    pub fn connection(mut self, connection: impl Into<String>) -> Self {
        self.connection = connection.into();
        self
    }

    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }
}

impl Default for DistributedStore {
    fn default() -> Self {
        Self::new()
    }
}

// a test that replaced the `distributed` store keeps every connection in the replacement
pub(crate) fn on(connection: &str) -> laravel::Result<Repository> {
    let config = laravel::config();
    let Some(StoreConfig::Custom(store)) = config.cache.stores.get(DRIVER) else {
        return laravel::cache::store(DRIVER);
    };
    if store.driver != DRIVER {
        return laravel::cache::store(DRIVER);
    }
    let name = format!("{DRIVER}:{connection}");
    let manager = laravel::cache::manager();
    if !manager.store_names().contains(&name) {
        let owner = format!("cache store `{DRIVER}`");
        let prefix = DriverSettings::downcast::<DistributedStore>(store.settings.as_ref(), owner)?.prefix.clone();
        let settings = DistributedStore::new().connection(connection).prefix(prefix);
        manager.add_store(name.clone(), UnprefixedStore::new(settings, config.cache.prefix.clone()));
    }

    laravel::cache::store(&name)
}

// without CACHE_PREFIX, which differs in each application, every service meets on one key
pub(crate) struct UnprefixedStore {
    settings: DistributedStore,
    application_prefix: String,
}

static INCREMENT: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r"if redis.call('exists', KEYS[1]) == 1 then return redis.call('incrby', KEYS[1], ARGV[1]) end
        return false",
    )
});

impl UnprefixedStore {
    pub(crate) fn new(settings: DistributedStore, application_prefix: String) -> Self {
        Self {
            settings,
            application_prefix,
        }
    }

    fn key(&self, key: &str) -> String {
        let key = key.strip_prefix(self.application_prefix.as_str()).unwrap_or(key);

        format!("{}{key}", self.settings.prefix)
    }

    fn connection(&self) -> laravel::Result<Connection> {
        redis::connection(&self.settings.connection)
    }
}

impl Store for UnprefixedStore {
    async fn get(&self, key: &str) -> laravel::Result<Option<String>> {
        Ok(self.connection()?.get(self.key(key)).await?)
    }

    async fn put(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<()> {
        Ok(self.connection()?.pset_ex(self.key(key), value, milliseconds(ttl)).await?)
    }

    async fn add(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<bool> {
        let only_new = SetOptions::default()
            .conditional_set(ExistenceCheck::NX)
            .with_expiration(SetExpiry::PX(milliseconds(ttl)));
        let stored = self.connection()?.set_options(self.key(key), value, only_new).await?;

        Ok(stored.is_some())
    }

    async fn increment(&self, key: &str, by: i64) -> laravel::Result<Option<i64>> {
        Ok(INCREMENT
            .key(self.key(key))
            .arg(by)
            .invoke_async(&mut self.connection()?)
            .await?)
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        Ok(self.connection()?.del(self.key(key)).await? > 0)
    }

    async fn flush(&self) -> laravel::Result<()> {
        Err(laravel::Error::msg(format!(
            "a `{DRIVER}` cache store holds the values of every service and can't be flushed"
        )))
    }
}
