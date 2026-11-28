//! 一条连接上开过的会话：DLL 报的会话号只在本连接内有效，Router 里用的是 Server 分配的全局号。
//!
//! 按连接隔离会话编号，避免不同进程或重连后的会话相互影响。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use qingjian_platform::protocol::{ClientMessage, ServerMessage, SessionId};

use super::Inbound;

/// 全局会话号，从 1 起；0 留给 [`NO_SESSION`]。
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// 不属于任何会话的消息（临时连接上的 `ImeSwitched`）交给 Router 时用的号。
const NO_SESSION: SessionId = SessionId(0);

/// 本连接的会话号对照：DLL 报的号 → 全局号。
#[derive(Default)]
pub struct ConnectionSessions {
    open: HashMap<SessionId, SessionId>,
}

impl ConnectionSessions {
    /// 把 DLL 报的会话号换成全局号。
    pub fn inbound(&mut self, mut message: ClientMessage) -> Inbound {
        let local = *message.session_mut();
        let global = match &message {
            ClientMessage::OpenSession { .. } => {
                if self.open.contains_key(&local) {
                    return Inbound::Reject;
                }
                let global = SessionId(NEXT_SESSION.fetch_add(1, Ordering::Relaxed));
                self.open.insert(local, global);
                global
            }
            ClientMessage::CloseSession { .. } => match self.open.remove(&local) {
                Some(global) => global,
                None => return Inbound::Ignore,
            },
            // DLL 被停用后用一条临时连接发，不开会话；Router 只收状态条，不看会话号。
            ClientMessage::ImeSwitched { .. } => {
                self.open.get(&local).copied().unwrap_or(NO_SESSION)
            }
            _ => match self.open.get(&local) {
                Some(&global) => global,
                None => return Inbound::Reject,
            },
        };
        *message.session_mut() = global;
        Inbound::Forward { message, local }
    }

    /// 回包里的全局号换回 DLL 报的号。
    pub fn outbound(mut response: ServerMessage, local: SessionId) -> ServerMessage {
        *response.session_mut() = local;
        response
    }

    /// 还开着的会话的全局号：连接断了要照单关掉。
    pub fn drain(&mut self) -> impl Iterator<Item = SessionId> + '_ {
        self.open.drain().map(|(_, global)| global)
    }
}

#[cfg(test)]
mod tests {
    use super::{ConnectionSessions, Inbound};
    use qingjian_platform::protocol::{ClientMessage, SessionId};

    #[test]
    fn connections_allocate_distinct_sessions_and_drain_independently() {
        let mut first = ConnectionSessions::default();
        let mut second = ConnectionSessions::default();
        let local = SessionId(42);
        let open = || ClientMessage::OpenSession {
            session: local,
            app: None,
            protocol: qingjian_platform::protocol::PROTOCOL_VERSION,
        };
        let Inbound::Forward {
            message: ClientMessage::OpenSession { session: a, .. },
            ..
        } = first.inbound(open())
        else {
            panic!("first session should open");
        };
        let Inbound::Forward {
            message: ClientMessage::OpenSession { session: b, .. },
            ..
        } = second.inbound(open())
        else {
            panic!("second session should open");
        };
        assert_ne!(a, b);
        assert_eq!(first.drain().collect::<Vec<_>>(), vec![a]);
        assert_eq!(second.drain().collect::<Vec<_>>(), vec![b]);
    }
}
