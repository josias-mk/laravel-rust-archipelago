use laravel::model::{BelongsToMany, model};
use laravel::time::Timestamp;

use crate::models::Role;

#[model]
pub struct Permission {
    pub id: i64,
    pub name: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to_many]
    pub roles: BelongsToMany<Role>,
}
