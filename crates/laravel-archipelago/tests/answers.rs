mod common;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use laravel::config::{Config, Env};
use laravel::testing::prelude::*;
use archipelago::config::Archipelago;
use archipelago::rpc::auth::{Caller, Signature, Signed, generate};
use archipelago::rpc::{self, Call, answers};
use serde_json::{Value, json};

use crate::common::{ANALYTICS, GATEWAY, Grants, GrantsV2, IAM, service};

// each caller's signing and verifying keys, drawn once for the whole test binary
static ANALYTICS_KEYS: LazyLock<(String, String)> = LazyLock::new(generate);
static GATEWAY_KEYS: LazyLock<(String, String)> = LazyLock::new(generate);

const SIGNED: Signed = Signed {
    route: "/iam/rpc/1/grants",
    body: "{}",
    context: "{}",
};

#[answers(callers = [ANALYTICS])]
async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    Ok(common::grants(&message))
}

#[answers(callers = [ANALYTICS])]
async fn grants_in_one_service(message: GrantsV2) -> laravel::Result<Option<Vec<String>>> {
    Ok(Some(vec![format!("{}.signups.read", message.service)]))
}

// iam knows analytics and the gateway
fn iam() -> Application {
    service(IAM)
        .with_config(|config: &mut Config, _: &Env| {
            config
                .section_mut::<Archipelago>()
                .caller(ANALYTICS, ANALYTICS_KEYS.1.clone())
                .caller(GATEWAY, GATEWAY_KEYS.1.clone());
        })
        .create()
}

fn call(message: &str, version: u32, payload: Value, id: &str) -> Call {
    Call {
        service: IAM.to_owned(),
        message: message.to_owned(),
        version,
        payload,
        headers: BTreeMap::from([("call-id".to_owned(), id.to_owned())]),
    }
}

// `caller`'s signature, made `ago` seconds ago with `key`, as iam checks it
fn signed_by(caller: &str, key: &str, ago: i64) -> laravel::Result<Caller> {
    let at = laravel::now().timestamp().as_second() - ago;

    Signature::by(key, caller, at, &SIGNED)?.verify(&SIGNED)
}

fn analytics() -> Caller {
    signed_by(ANALYTICS, &ANALYTICS_KEYS.0, 0).expect("iam knows analytics")
}

async fn status_of(call: Call) -> u16 {
    rpc::answer(call, analytics())
        .await
        .expect_err("the call should be refused")
        .status()
        .as_u16()
}

#[laravel::test(app = iam)]
async fn iam_answers_the_permissions_of_ada(_app: Application) -> laravel::Result<()> {
    let answer = rpc::answer(call("grants", 1, json!({ "user_id": 42 }), "a1"), analytics()).await?;

    assert_eq!(answer, Some(json!(["analytics.signups.read"])));

    Ok(())
}

#[laravel::test(app = iam)]
async fn iam_has_nothing_to_answer_for_an_unknown_user(_app: Application) -> laravel::Result<()> {
    let answer = rpc::answer(call("grants", 1, json!({ "user_id": 99 }), "a2"), analytics()).await?;

    assert_eq!(answer, None);

    Ok(())
}

#[laravel::test(app = iam)]
async fn each_version_has_its_own_answer(_app: Application) -> laravel::Result<()> {
    let billing = json!({ "user_id": 42, "service": "billing" });
    let answer = rpc::answer(call("grants", 2, billing, "a3"), analytics()).await?;

    assert_eq!(answer, Some(json!(["billing.signups.read"])));

    Ok(())
}

#[laravel::test(app = iam)]
async fn an_unknown_message_or_version_is_refused(_app: Application) {
    assert_eq!(status_of(call("roles", 1, json!({}), "a4")).await, 400);
    assert_eq!(status_of(call("grants", 3, json!({ "user_id": 42 }), "a5")).await, 400);
}

#[laravel::test(app = iam)]
async fn the_gateway_may_not_ask_for_grants(_app: Application) -> laravel::Result<()> {
    let gateway = signed_by(GATEWAY, &GATEWAY_KEYS.0, 0)?;

    let error = rpc::answer(call("grants", 1, json!({ "user_id": 42 }), "a8"), gateway)
        .await
        .expect_err("Grants lists only analytics");

    assert_eq!(error.status().as_u16(), 403);

    Ok(())
}

#[laravel::test(app = iam)]
async fn a_signature_iam_cannot_trust_is_refused(_app: Application) {
    let status = |result: laravel::Result<Caller>| result.err().map(|error| error.status().as_u16());

    // signed by the gateway under analytics' name
    assert_eq!(status(signed_by(ANALYTICS, &GATEWAY_KEYS.0, 0)), Some(403));
    // a caller iam doesn't know
    assert_eq!(status(signed_by("billing", &ANALYTICS_KEYS.0, 0)), Some(403));
    // signed two minutes ago, past RPC_TIMESTAMP_TOLERANCE's 30 seconds
    assert_eq!(status(signed_by(ANALYTICS, &ANALYTICS_KEYS.0, 120)), Some(403));
}

#[laravel::test(app = iam)]
async fn a_message_that_breaks_its_rules_is_refused(_app: Application) {
    assert_eq!(status_of(call("grants", 1, json!({ "user_id": 0 }), "a6")).await, 422);
    assert_eq!(status_of(call("grants", 1, json!({ "user": 42 }), "a7")).await, 422);
}

