use common::foundation::enums::Service;
use common::iam::rpc::Grants;
use laravel::model::Relation;
use archipelago::rpc::answers;

use crate::models::{Permission, Role, User};

#[answers(callers = [Service::Analytics.name()])]
pub async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    let names = Permission::query()
        .has_where(Permission::roles, Role::users.exists_where(User::id.eq(message.user_id)))
        .order_by(Permission::name)
        .pluck(Permission::name)
        .await?;

    Ok(Some(names))
}
