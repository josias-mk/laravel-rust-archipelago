use laravel::console::{Console, command};
use laravel::db::{self, col};
use archipelago::__private::moment_only;

use crate::inbox::{INBOX, Status};

/// Delete the inbox rows handled or skipped, up to `--until` when given.
#[command("stream:prune-consumptions")]
pub async fn stream_prune_consumptions(
    /// Only the rows handled before this date, or this duration back from now such as 7d.
    #[arg(long)]
    until: Option<String>,
    console: &mut Console,
) -> laravel::Result<()> {
    // an event received again after its row is gone is handled again
    let before = match until {
        Some(until) => moment_only("until", &until)?,
        None => laravel::now().timestamp(),
    };
    let deleted = db::table(INBOX)
        .filter(col("status").is_in([Status::Handled, Status::Skipped]) & col("handled_at").lt(before))
        .delete()
        .await?;
    console.success(format!("{deleted} handled consumptions deleted."));

    Ok(())
}
