use common::iam::shadows::UserShadow;
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;

pub fn archipelago(config: &mut Config, _env: &Env) {
    // notifications keeps a copy of iam's users.
    config.section_mut::<Archipelago>().keep::<UserShadow>();
}
