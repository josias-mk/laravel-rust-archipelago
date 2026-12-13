use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum NotificationType {
    Welcome,
}

#[model]
pub struct Notification {
    pub id: i64,
    pub user_id: i64,
    pub r#type: NotificationType,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
