use std::time::Duration;

use crate::Archipelago;
use crate::stream::handling;
use crate::stream::{Envelope, HandleNext, StreamInterceptor};

pub struct HandleOnce;

impl StreamInterceptor for HandleOnce {
    async fn handling(&self, envelope: &Envelope, handler: &str, next: HandleNext<'_>) -> laravel::Result<()> {
        let (service, kept_for) = {
            let config = laravel::config();
            let archipelago = config.section::<Archipelago>();
            (archipelago.name.clone(), Duration::from(archipelago.consumer_handled_keep_time))
        };
        let transport = handling::transport(&envelope.stream).await?;
        if transport.was_handled(&service, envelope, handler).await? {
            return Ok(());
        }
        next.run().await?;

        transport.record_handled(&service, envelope, handler, kept_for).await
    }
}
