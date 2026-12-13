use common::foundation::enums::Locale;
use laravel::mail::{Mailable, Message};
use laravel::view::{data, view};

pub struct Welcome {
    pub name: String,
    pub locale: Locale,
}

impl Mailable for Welcome {
    fn build(&self) -> laravel::Result<Message> {
        let (subject, template) = match self.locale {
            Locale::Fr => ("Bienvenue", "mail.welcome-fr"),
            Locale::En => ("Welcome", "mail.welcome-en"),
        };

        Ok(Message::new()
            .subject(subject)
            .view(view(template, data! { name => self.name })))
    }
}
