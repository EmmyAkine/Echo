# Echo

Echo is a desktop–Android companion that connects a PC and a phone over the
local network to exchange data and control, starting with connection
establishment and growing toward file transfer, clipboard sync, notifications,
and more. Everything runs on a versioned wire protocol (`crates/protocol`), a
transport layer that owns the sockets and turns raw packets into typed events
for the application layer to react to (`crates/transport`), and two platform
front-ends: a desktop binary (`crates/desktop`) and an Android library exposed
to Kotlin via JNI (`crates/android`). The project is built milestone-by-milestone
as a strictly sequential, tagged, tested series of checkpoints, so each new
stage ships without breaking what came before.