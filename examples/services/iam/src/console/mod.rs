use laravel::schedule::{self, Schedule};

#[schedule::tasks]
fn stream_maintenance(schedule: &mut Schedule) {
    // For handlers using defer.
    schedule.command("stream:flush-failures --until=7d").daily();
    // iam is the only emitter on the default stream; seven days stay for stream:replay.
    schedule.command("stream:prune --until=7d").daily();
}
