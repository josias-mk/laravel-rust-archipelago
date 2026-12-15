mod common;

use archipelago::rpc::answers;

use crate::common::{ANALYTICS, Grants, IAM, service};

#[answers(callers = [ANALYTICS])]
async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    Ok(common::grants(&message))
}

#[answers(callers = [ANALYTICS])]
async fn grants_from_roles(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    Ok(common::grants(&message))
}

#[tokio::test]
async fn iam_does_not_start_when_two_functions_answer_grants() {
    let error = service(IAM)
        .create()
        .boot()
        .await
        .expect_err("iam answers Grants twice")
        .to_string();

    let words: Vec<&str> = error.split_whitespace().collect();

    assert!(error.contains("a message is answered by two functions: grants version 1: "), "{error}");
    assert!(words.contains(&"answered_twice::grants"), "{error}");
    assert!(words.contains(&"answered_twice::grants_from_roles"), "{error}");
}
