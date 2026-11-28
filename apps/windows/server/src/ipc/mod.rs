//! Server 与 DLL 之间的传输。线上帧格式在 [`qingjian_platform::protocol`]（两端共用），
//! 这层只提供双工字节流上的消息循环（[`serve`]）与具体传输（命名管道 [`pipe`]）。

mod inbound;
#[cfg(windows)]
pub mod pipe;
mod sessions;
mod work;

pub use qingjian_platform::protocol::{CodecError, read_message, write_message};
pub use work::Work;

use std::io::{Read, Write};

use qingjian_platform::protocol::{ClientMessage, ServerMessage};

use self::inbound::Inbound;
use self::sessions::ConnectionSessions;

use crate::dispatch::Router;

/// 在一条已连上的双工流上服务一个客户端：读消息、交给 Router、写回，直到对端在帧边界关闭。
pub fn serve<S: Read + Write>(stream: &mut S, router: &mut Router) -> Result<(), CodecError> {
    let mut sessions = ConnectionSessions::default();
    let result = pump(stream, &mut sessions, |message| Ok(router.handle(message)));
    for session in sessions.drain() {
        router.handle(ClientMessage::CloseSession { session });
    }
    result
}

/// 内存流和命名管道共用会话转换，断开后由调用方清理未结束的会话。
fn pump<S: Read + Write>(
    stream: &mut S,
    sessions: &mut ConnectionSessions,
    mut dispatch: impl FnMut(ClientMessage) -> Result<Option<ServerMessage>, CodecError>,
) -> Result<(), CodecError> {
    while let Some(message) = read_message::<_, ClientMessage>(&mut *stream)? {
        let (message, local) = match sessions.inbound(message) {
            Inbound::Forward { message, local } => (message, local),
            Inbound::Ignore => continue,
            Inbound::Reject => {
                tracing::warn!("Invalid connection session, disconnecting");
                break;
            }
        };
        if let Some(response) = dispatch(message)? {
            write_message(&mut *stream, &ConnectionSessions::outbound(response, local))?;
        }
    }
    Ok(())
}
