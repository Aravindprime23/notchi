//! Internet perdido y recuperado (spec de avisos y HUDs, 6.4; D95): el
//! evento `NetworkStatusChanged` de WinRT, que llega al thread pool, mira el
//! nivel de conectividad del perfil de Internet y lo manda a la app. No hace
//! ninguna petición: Windows ya sabe si hay Internet.

use crate::events::{AppEvent, EventSink};
use windows::Foundation::EventRegistrationToken;
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler};

pub struct NetworkService {
    token: EventRegistrationToken,
}

impl NetworkService {
    /// Se apunta a los cambios de red y manda el estado de ahora (la app lo
    /// guarda sin avisar).
    pub fn start(sink: EventSink) -> windows::core::Result<Self> {
        let s = sink.clone();
        let handler = NetworkStatusChangedEventHandler::new(move |_| {
            let (online, wifi) = snapshot();
            s.send(AppEvent::Network { online, wifi });
            Ok(())
        });
        let token = NetworkInformation::NetworkStatusChanged(&handler)?;
        // El primero, en un hilo corto: el hilo de UI no espera a WinRT.
        let _ = std::thread::Builder::new().name("notchi-network".into()).spawn(move || {
            crate::services::background_thread();
            let (online, wifi) = snapshot();
            sink.send(AppEvent::Network { online, wifi });
        });
        Ok(Self { token })
    }
}

impl Drop for NetworkService {
    fn drop(&mut self) {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(self.token);
    }
}

/// Si hay Internet (`InternetAccess`, o `ConstrainedInternetAccess`: un
/// portal cautivo o una sonda que falla tras una VPN cuentan como conectado)
/// y el nombre de la Wi-Fi si es por Wi-Fi. Sin perfil: sin Internet.
fn snapshot() -> (bool, Option<String>) {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return (false, None);
    };
    let online = profile
        .GetNetworkConnectivityLevel()
        .is_ok_and(|l| l == NetworkConnectivityLevel::InternetAccess || l == NetworkConnectivityLevel::ConstrainedInternetAccess);
    let wifi = profile
        .IsWlanConnectionProfile()
        .unwrap_or(false)
        .then(|| profile.WlanConnectionProfileDetails().and_then(|d| d.GetConnectedSsid()).ok())
        .flatten()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    (online, wifi)
}
