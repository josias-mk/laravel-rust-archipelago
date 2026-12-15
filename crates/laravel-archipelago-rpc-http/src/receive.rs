use std::collections::BTreeMap;

use laravel::axum::http::HeaderMap;
use laravel::prelude::*;
use archipelago::config::Archipelago;
use archipelago::rpc::auth::{Signature, Signed};
use archipelago::rpc::{self, Call};
use serde_json::Value;

use crate::headers;

pub async fn receive(
    version: u32,
    message: String,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> laravel::Result<Response> {
    let body = String::from_utf8_lossy(body);
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let context = header(headers::CONTEXT).unwrap_or("{}");
    let signature = Signature {
        caller: header(headers::CALLER).unwrap_or_default().to_owned(),
        timestamp: header(headers::TIMESTAMP).unwrap_or_default().to_owned(),
        value: header(headers::SIGNATURE).unwrap_or_default().to_owned(),
    };
    let caller = signature.verify(&Signed {
        route: path,
        body: &body,
        context,
    })?;

    let mut payload: Value =
        serde_json::from_str(&body).map_err(|error| laravel::abort_with(400, error.to_string()))?;
    let call = Call {
        service: laravel::config().section::<Archipelago>().name.clone(),
        message,
        version,
        payload: payload["payload"].take(),
        headers: serde_json::from_str::<BTreeMap<String, String>>(context)
            .map_err(|error| laravel::abort_with(400, error.to_string()))?,
    };

    let response = match rpc::answer(call, caller).await? {
        Some(answer) => Json(answer).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    };

    Ok(response.with_header(headers::ANSWER, "1"))
}
