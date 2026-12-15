use std::time::Duration;

use laravel::http::client::{self, Error as ClientError};
use archipelago::config::Archipelago;
use archipelago::rpc::auth::{Signature, Signed};
use archipelago::rpc::{Call, RpcTransport, Unavailable};
use serde_json::{Value, json};

use crate::breaker::Breaker;
use crate::config::RpcHttp;
use crate::headers;

pub struct HttpTransport {
    config: RpcHttp,
    timeout: Duration,
    breaker: Breaker,
}

impl HttpTransport {
    // RPC_TIMEOUT, RPC_BREAKER_FAILURE_COUNT and RPC_BREAKER_OPEN_TIME are the core's settings
    pub fn new(config: RpcHttp, archipelago: &Archipelago) -> Self {
        let breaker = Breaker::new(
            archipelago.rpc_breaker_failure_count,
            Duration::from(archipelago.rpc_breaker_open_time),
        );

        Self {
            config,
            timeout: Duration::from(archipelago.rpc_timeout),
            breaker,
        }
    }
}

impl RpcTransport for HttpTransport {
    async fn invoke(&self, call: &Call) -> laravel::Result<Option<Value>> {
        if self.breaker.is_open(&call.service) {
            return Err(unavailable(call, "put aside after failed calls".to_owned()));
        }

        let host = self.config.host(&call.service).ok_or_else(|| {
            laravel::Error::msg(format!(
                "{} isn't a service this one calls: declare its address with `RpcHttp::service`",
                call.service
            ))
        })?;
        let path = self
            .config
            .path(&call.service, &call.version.to_string(), &call.message);
        let body = json!({ "payload": call.payload }).to_string();
        let context = serde_json::to_string(&call.headers)?;
        let signature = Signature::of(&Signed {
            route: &path,
            body: &body,
            context: &context,
        })?;

        let response = client::post(format!("{}{path}", host.trim_end_matches('/')))
            .accept_json()
            .header(headers::CALLER, signature.caller)
            .header(headers::TIMESTAMP, signature.timestamp)
            .header(headers::CONTEXT, context)
            .header(headers::SIGNATURE, signature.value)
            .body(body, "application/json")
            .timeout(self.timeout)
            .await;

        let response = match response {
            Ok(response) => response,
            Err(ClientError::Connection(error)) => {
                self.breaker.failed(&call.service);

                return Err(unavailable(call, error.to_string()));
            }
            Err(error) => {
                self.breaker.failed(&call.service);

                return Err(error.into());
            }
        };

        if response.server_error() {
            self.breaker.failed(&call.service);
        } else {
            self.breaker.succeeded(&call.service);
        }

        if (response.successful() || response.status() == 404) && response.header(headers::ANSWER).is_none() {
            return Err(laravel::Error::msg(format!(
                "{host}{path} answered {} without being an Archipelago receiver: check the address of {}",
                response.status(),
                call.service
            )));
        }
        if response.status() == 404 {
            return Ok(None);
        }
        if !response.successful() {
            return Err(laravel::Error::msg(format!(
                "{} answered {} to {} with {}: {}",
                call.service,
                call.message,
                path,
                response.status(),
                response.text()
            )));
        }

        Ok(Some(response.json()?))
    }
}

fn unavailable(call: &Call, reason: String) -> laravel::Error {
    Unavailable {
        service: call.service.clone(),
        message: call.message.clone(),
        reason,
    }
    .into()
}
