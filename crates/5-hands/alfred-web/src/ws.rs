//! Настоящий транспорт: WebSocket по локальному TCP без TLS (только 127.0.0.1).

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use tungstenite_plain::{Error as WsError, Message, WebSocket};

use crate::error::WebError;
use crate::port::DebugEndpoint;
use crate::rpc::Transport;

/// На порту никого нет: браузер закрыт. Любая другая ошибка значит, что там кто-то есть.
pub(crate) const NOBODY: WebError = WebError::Io("нет соединения с Chrome");

/// WebSocket к Chrome.
pub struct WsTransport {
    ws: WebSocket<TcpStream>,
    raw: TcpStream,
}

impl WsTransport {
    /// Подключиться к браузерному сокету Chrome на локальной машине.
    pub fn connect(endpoint: &DebugEndpoint, timeout: Duration) -> Result<Self, WebError> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
        let tcp = TcpStream::connect_timeout(&addr, timeout).map_err(|_| NOBODY)?;
        let _ = tcp.set_nodelay(true);
        // Рукопожатие не должно висеть вечно.
        tcp.set_read_timeout(Some(timeout))
            .and_then(|()| tcp.set_write_timeout(Some(timeout)))
            .map_err(|_| WebError::Io("сокет"))?;
        let raw = tcp.try_clone().map_err(|_| WebError::Io("сокет"))?;
        let (ws, _) = tungstenite_plain::client(endpoint.ws_url().as_str(), tcp)
            .map_err(|_| WebError::Io("рукопожатие WebSocket"))?;
        Ok(Self { ws, raw })
    }
}

impl Transport for WsTransport {
    fn send(&mut self, text: &str) -> Result<(), WebError> {
        self.ws
            .send(Message::text(text))
            .map_err(|_| WebError::Io("отправка в Chrome"))
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WebError> {
        let step = timeout.max(Duration::from_millis(1));
        self.raw
            .set_read_timeout(Some(step))
            .map_err(|_| WebError::Io("сокет"))?;
        match self.ws.read() {
            Ok(Message::Text(t)) => Ok(Some(t.as_str().to_owned())),
            Ok(Message::Close(_)) | Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                Err(WebError::Io("Chrome закрыл соединение"))
            }
            Ok(_) => Ok(None),
            Err(WsError::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(_) => Err(WebError::Io("чтение из Chrome")),
        }
    }
}
