use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, LazyLock};

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::Archipelago;
use crate::rpc::interceptors::AnyRpcInterceptor;
use crate::rpc::{Call, Message, Next, RpcInterceptors};
use crate::rpc::auth::Caller;

// A function marked #[answers], found when the service receives a call...
#[doc(hidden)]
pub struct __Answer {
    pub service: &'static str,
    pub message: &'static str,
    pub version: u32,
    pub function: fn() -> &'static str,
    pub callers: fn() -> Vec<&'static str>,
    pub handle: fn(Value) -> BoxFuture<'static, laravel::Result<Option<Value>>>,
    pub interceptors: fn() -> Vec<Arc<dyn AnyRpcInterceptor>>,
}

inventory::collect!(__Answer);

// two functions for one message: only one of them would ever run
pub(crate) fn answered_twice() -> Vec<String> {
    let mut seen = HashMap::new();
    let mut twice = Vec::new();
    for answer in inventory::iter::<__Answer>() {
        let function = (answer.function)();
        if let Some(first) = seen.insert((answer.service, answer.message, answer.version), function) {
            twice.push(format!("{} version {}: {first} and {function}", answer.message, answer.version));
        }
    }

    twice
}

// every caller that `service`'s #[answers] functions name, once each
pub(crate) fn named_callers(service: &str) -> Vec<&'static str> {
    let mut callers: Vec<&'static str> = inventory::iter::<__Answer>()
        .filter(|answer| answer.service == service)
        .flat_map(|answer| (answer.callers)())
        .collect();
    callers.sort_unstable();
    callers.dedup();

    callers
}

struct Answering {
    callers: Vec<&'static str>,
    handle: fn(Value) -> BoxFuture<'static, laravel::Result<Option<Value>>>,
    interceptors: Vec<Arc<dyn AnyRpcInterceptor>>,
}

// every answer of the program, by service, message and version, with its own interceptors built once
fn answering<'a>(service: &'a str, message: &'a str, version: u32) -> Option<&'a Answering> {
    static INDEX: LazyLock<HashMap<(&'static str, &'static str, u32), Answering>> = LazyLock::new(|| {
        inventory::iter::<__Answer>()
            .map(|answer| {
                let answering = Answering {
                    callers: (answer.callers)(),
                    handle: answer.handle,
                    interceptors: (answer.interceptors)(),
                };

                ((answer.service, answer.message, answer.version), answering)
            })
            .collect()
    });

    INDEX.get(&(service, message, version))
}

pub async fn answer(call: Call, caller: Caller) -> laravel::Result<Option<Value>> {
    let config = laravel::config();
    let service = &config.section::<Archipelago>().name;
    let Some(answering) = answering(service, &call.message, call.version) else {
        return Err(laravel::abort_with(
            400,
            format!("{service} doesn't answer {} version {}", call.message, call.version),
        ));
    };
    if !answering.callers.contains(&caller.name()) {
        return Err(laravel::abort(403));
    }

    let mut interceptors = laravel::resolve::<RpcInterceptors>().await?.list().to_vec();
    interceptors.extend(answering.interceptors.iter().cloned());

    let handle = answering.handle;
    let answer = || -> BoxFuture<'_, laravel::Result<Option<Value>>> { handle(call.payload.clone()) };

    Next::new(&call, &interceptors, &answer).run().await
}

#[doc(hidden)]
pub async fn __answer<M, F, Fut>(payload: Value, function: F) -> laravel::Result<Option<Value>>
where
    M: Message,
    F: FnOnce(M) -> Fut,
    Fut: Future<Output = laravel::Result<Option<M::Answer>>>,
{
    let message: M = serde_json::from_value(payload).map_err(|error| laravel::abort_with(422, error.to_string()))?;
    message.validate().await?;

    match function(message).await? {
        Some(answer) => Ok(Some(serde_json::to_value(answer)?)),
        None => Ok(None),
    }
}
