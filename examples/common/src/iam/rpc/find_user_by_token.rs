use laravel::validation::Validate;
use archipelago::rpc::Message;
use serde::{Deserialize, Serialize};

use crate::foundation::enums::Service;

// The token's user; no answer for an unknown or expired token.
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = Service::Iam.name(), answer = i64)]
pub struct FindUserByToken {
    #[validate(required)]
    pub token: String,
}
