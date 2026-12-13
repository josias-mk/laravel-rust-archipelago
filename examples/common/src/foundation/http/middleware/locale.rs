use laravel::context;
use laravel::http::{Next, Request, Response, middleware};

use crate::foundation::enums::Locale;

#[middleware]
pub async fn set_locale(request: Request, next: Next) -> laravel::Result<Response> {
    let locale = request
        .header("accept-language")
        .map_or(Locale::default(), Locale::from_accept_language);

    context::add("locale", locale);

    Ok(next.run(request).await)
}
