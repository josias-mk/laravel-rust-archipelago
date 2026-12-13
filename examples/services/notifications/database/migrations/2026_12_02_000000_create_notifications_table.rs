use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("notifications", |table| {
            table.id();
            table.big_integer("user_id").index();
            table.string("type");
            table.timestamps();
        })
        .await
}
