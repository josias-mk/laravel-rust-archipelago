use laravel::validation::Validate;
use archipelago::rpc::Message;
use serde::{Deserialize, Serialize};

use crate::foundation::enums::Service;

// Version 1 returned permissions for every service.
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = Service::Iam.name(), name = "grants", version = 2, answer = Vec<String>)]
pub struct GrantsV2 {
    #[validate(min_value(1))]
    pub user_id: i64,
    #[validate(required)]
    pub service: String,
}
