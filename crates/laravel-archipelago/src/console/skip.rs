use laravel::config::Section;
use laravel::console::{Console, command};
use laravel::time::{Span, Timestamp, civil};

use crate::Archipelago;
use crate::stream::Position;
use crate::stream::streams::Streams;

/// Set aside the oldest event this service is stuck on, or every event up to a date: it won't handle them.
#[command("stream:skip")]
pub async fn stream_skip(
    /// A date such as "2026-12-02 12:00", a duration back from now such as 7d, or an entry of the stream such as 1733130000000-0.
    #[arg(long)]
    until: Option<String>,
    /// The stream, `default` when left out.
    #[arg(long)]
    stream: Option<String>,
    archipelago: Section<Archipelago>,
    console: &mut Console,
) -> laravel::Result<()> {
    let stream = stream.unwrap_or_else(|| "default".to_owned());
    let transport = laravel::resolve::<Streams>().await?.transport(&stream).await?;

    let Some(until) = until else {
        match transport.skip_oldest(&archipelago.name, &stream).await? {
            Some(envelope) => console.success(format!("{} ({}) skipped.", envelope.name, envelope.id)),
            None => console.info(format!("{} isn't stuck on any event.", archipelago.name)),
        }
        return Ok(());
    };

    let skipped = transport
        .skip_until(&archipelago.name, &stream, position(&until)?)
        .await?;
    console.success(format!("{skipped} events skipped."));

    Ok(())
}

// a date or a duration; anything else is an entry of the driver's own, which the driver reads or refuses
pub(crate) fn position(value: &str) -> laravel::Result<Position> {
    Ok(match moment(value)? {
        Some(at) => Position::At(at),
        None => Position::Entry(value.to_owned()),
    })
}

// a date such as "2026-12-02 09:00", or a duration back from now such as `7d`; `None` for anything else
pub(crate) fn moment(value: &str) -> laravel::Result<Option<Timestamp>> {
    if let Ok(date) = value.replacen(' ', "T", 1).parse::<civil::DateTime>() {
        return Ok(Some(laravel::now().time_zone().to_zoned_datetime(date)?.timestamp()));
    }
    if let Ok(ago) = value.parse::<Span>() {
        return Ok(Some(laravel::now().checked_sub(ago)?.timestamp()));
    }

    Ok(None)
}

/// As `moment`, refusing anything else: for the options that take no entry of the stream.
pub fn moment_only(option: &str, value: &str) -> laravel::Result<Timestamp> {
    moment(value)?.ok_or_else(|| {
        laravel::Error::msg(format!(
            "`--{option}={value}` is neither a date such as \"2026-12-02 09:00\" nor a duration such as 7d"
        ))
    })
}
