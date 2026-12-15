mod common;

use std::collections::BTreeMap;

use laravel::testing::prelude::*;
use archipelago::rpc::{self, Call, answers};
use serde_json::{Value, json};

use crate::common::{Grants, GrantsV2, service};

#[answers]
async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    Ok(common::grants(&message))
}

#[answers]
async fn grants_in_one_service(message: GrantsV2) -> laravel::Result<Option<Vec<String>>> {
    Ok(Some(vec![format!("{}.signups.read", message.service)]))
}

fn iam() -> Application {
    service("iam").create()
}

fn call(message: &str, version: u32, payload: Value, id: &str) -> Call {
    Call {
        service: "iam".to_owned(),
        message: message.to_owned(),
        version,
        payload,
        headers: BTreeMap::from([("call-id".to_owned(), id.to_owned())]),
    }
}

async fn status_of(call: Call) -> u16 {
    rpc::answer(call)
        .await
        .expect_err("the call should be refused")
        .status()
        .as_u16()
}

#[laravel::test(app = iam)]
async fn iam_answers_the_permissions_of_ada(_app: Application) -> laravel::Result<()> {
    let answer = rpc::answer(call("grants", 1, json!({ "user_id": 42 }), "a1")).await?;

    assert_eq!(answer, Some(json!(["analytics.signups.read"])));

    Ok(())
}

#[laravel::test(app = iam)]
async fn iam_has_nothing_to_answer_for_an_unknown_user(_app: Application) -> laravel::Result<()> {
    let answer = rpc::answer(call("grants", 1, json!({ "user_id": 99 }), "a2")).await?;

    assert_eq!(answer, None);

    Ok(())
}

#[laravel::test(app = iam)]
async fn each_version_has_its_own_answer(_app: Application) -> laravel::Result<()> {
    let answer = rpc::answer(call("grants", 2, json!({ "user_id": 42, "service": "billing" }), "a3")).await?;

    assert_eq!(answer, Some(json!(["billing.signups.read"])));

    Ok(())
}

#[laravel::test(app = iam)]
async fn an_unknown_message_or_version_is_refused(_app: Application) {
    assert_eq!(status_of(call("roles", 1, json!({}), "a4")).await, 400);
    assert_eq!(status_of(call("grants", 3, json!({ "user_id": 42 }), "a5")).await, 400);
}

#[laravel::test(app = iam)]
async fn a_message_that_breaks_its_rules_is_refused(_app: Application) {
    assert_eq!(status_of(call("grants", 1, json!({ "user_id": 0 }), "a6")).await, 422);
    assert_eq!(status_of(call("grants", 1, json!({ "user": 42 }), "a7")).await, 422);
}

