//! Port of `Raven.Client/Documents/Subscriptions/SubscriptionOpeningStrategy.cs` and
//! `SubscriptionMode.cs`.

use crate::documents::indexes::server_enum;

server_enum! {
    /// Port of `SubscriptionOpeningStrategy`: what a worker does when another worker holds
    /// the subscription.
    pub enum SubscriptionOpeningStrategy {
        /// `OpenIfFree`: connect only if no other worker is connected (the default); fail
        /// with [`Error::SubscriptionInUse`](crate::Error::SubscriptionInUse) otherwise.
        OpenIfFree,
        /// `TakeOver`: connect anyway, dropping the connected worker (unless it took over
        /// too).
        TakeOver,
        /// `WaitForFree`: keep trying until the connected worker disconnects.
        WaitForFree,
        /// `Concurrent`: process the subscription together with other concurrent workers.
        Concurrent,
    }
}

server_enum! {
    /// Port of `SubscriptionMode`.
    pub enum SubscriptionMode {
        /// `None`.
        None,
        /// `Single`: one worker at a time.
        Single,
        /// `Concurrent`: several concurrent workers.
        Concurrent,
    }
}
