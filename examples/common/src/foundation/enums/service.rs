// The example's services, by the name each one runs under as SERVICE_NAME.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Iam,
    Analytics,
    Notifications,
}

impl Service {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Iam => "iam",
            Self::Analytics => "analytics",
            Self::Notifications => "notifications",
        }
    }
}
