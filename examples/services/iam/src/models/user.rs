use common::foundation::enums::Locale;
use common::iam::shadows::UserShadow;
use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::{BelongsToMany, model};
use laravel::time::Timestamp;
use archipelago::shadow::shadowed;

use crate::models::Role;

#[shadowed(UserShadow)]
#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    // Locale recorded at registration.
    pub locale: Locale,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to_many]
    pub roles: BelongsToMany<Role>,
}
