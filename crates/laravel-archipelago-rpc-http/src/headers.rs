pub(crate) const CALLER: &str = "x-rpc-caller";
pub(crate) const TIMESTAMP: &str = "x-rpc-timestamp";
pub(crate) const CONTEXT: &str = "x-rpc-context";
pub(crate) const SIGNATURE: &str = "x-rpc-signature";
// only a response carrying it comes from an Archipelago receiver, not from a web server or a proxy
pub(crate) const ANSWER: &str = "x-rpc-answer";
