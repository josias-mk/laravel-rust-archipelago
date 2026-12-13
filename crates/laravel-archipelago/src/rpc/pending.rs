use std::collections::BTreeMap;
use std::future::IntoFuture;

use futures_util::future::BoxFuture;
use uuid::Uuid;

use crate::rpc::calls::Calls;
use crate::rpc::{CALL_ID_HEADER, Call, Message, RpcInterceptors};

pub struct PendingCall<M: Message> {
    message: M,
    #[cfg(feature = "distributed-cache")]
    connection: Option<String>,
}

impl<M: Message> PendingCall<M> {
    pub(crate) fn new(message: M) -> Self {
        Self {
            message,
            #[cfg(feature = "distributed-cache")]
            connection: None,
        }
    }

    #[cfg(feature = "distributed-cache")]
    #[must_use]
    pub fn connection(mut self, connection: impl Into<String>) -> Self {
        self.connection = Some(connection.into());
        self
    }

    #[cfg(feature = "distributed-cache")]
    pub async fn remember(
        self,
        key: &str,
        ttl: impl Into<laravel::time::ZonedDateTimeArithmetic>,
    ) -> laravel::Result<Option<M::Answer>> {
        let cache = match self.connection.as_deref() {
            Some(connection) => crate::cache::on(connection)?,
            None => laravel::cache::store(crate::cache::DRIVER)?,
        };
        match cache.get::<M::Answer>(key).await {
            Ok(Some(answer)) => return Ok(Some(answer)),
            Ok(None) => {}
            Err(error) => tracing::warn!(key, %error, "Asked again for a remembered answer that couldn't be read"),
        }
        let Some(answer) = self.send().await? else {
            return Ok(None);
        };
        cache.put(key, &answer, ttl).await?;

        Ok(Some(answer))
    }

    async fn send(self) -> laravel::Result<Option<M::Answer>> {
        self.message.validate().await?;

        call(&self.message).await
    }
}

impl<M: Message> IntoFuture for PendingCall<M> {
    type Output = laravel::Result<Option<M::Answer>>;
    type IntoFuture = BoxFuture<'static, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.send())
    }
}

async fn call<M: Message>(message: &M) -> laravel::Result<Option<M::Answer>> {
    let calls = laravel::resolve::<Calls>().await?;
    let mut call = Call {
        service: M::SERVICE.to_owned(),
        message: M::NAME.to_owned(),
        version: M::VERSION,
        payload: serde_json::to_value(message)?,
        headers: BTreeMap::from([(CALL_ID_HEADER.to_owned(), Uuid::new_v4().to_string())]),
    };

    for interceptor in laravel::resolve::<RpcInterceptors>().await?.list() {
        interceptor.outgoing(&mut call);
    }
    let answer = match calls.fake() {
        Some(fake) => fake.answer(&call)?,
        None => calls.transport().await?.invoke(&call).await?,
    };

    Ok(answer.map(serde_json::from_value).transpose()?)
}
