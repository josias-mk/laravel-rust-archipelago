use std::sync::{Arc, Mutex};

use laravel::container::Container;
use tokio::sync::OnceCell;

use crate::Archipelago;
use crate::rpc::drivers::{self, AnyRpcTransport};
use crate::sync::lock;
use crate::testing::rpc::FakeCalls;

// What one application keeps about its calls: its transport, built at the first call, and the fakes
// that replace it in a test
pub(crate) struct Calls {
    app: Container,
    transport: OnceCell<Arc<dyn AnyRpcTransport>>,
    fakes: Mutex<Vec<Arc<FakeCalls>>>,
}

impl Calls {
    pub(crate) fn new(app: Container) -> Self {
        Self {
            app,
            transport: OnceCell::new(),
            fakes: Mutex::new(Vec::new()),
        }
    }

    pub(crate) async fn transport(&self) -> laravel::Result<&Arc<dyn AnyRpcTransport>> {
        self.transport
            .get_or_try_init(|| {
                let driver = &self.app.config().section::<Archipelago>().rpc_driver;

                drivers::resolve(self.app.clone(), driver)
            })
            .await
    }

    pub(crate) fn fake(&self) -> Option<Arc<FakeCalls>> {
        lock(&self.fakes).last().cloned()
    }

    pub(crate) fn push_fake(&self, fake: Arc<FakeCalls>) {
        lock(&self.fakes).push(fake);
    }

    pub(crate) fn remove_fake(&self, fake: &Arc<FakeCalls>) {
        lock(&self.fakes).retain(|active| !Arc::ptr_eq(active, fake));
    }
}
