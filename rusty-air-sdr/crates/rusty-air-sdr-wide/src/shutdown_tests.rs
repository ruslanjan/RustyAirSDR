// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

#[test]
fn a_full_control_queue_still_delivers_shutdown_before_join() {
    // A delayed reader models a worker in the middle of a block. The
    // bounded receive makes a lost stop request fail instead of hanging.
    let (ctl, commands) = bounded(1);
    ctl.send(Control::Clear).unwrap();
    let (done, result) = bounded(1);
    let (ready, start) = bounded(1);
    let reader = std::thread::spawn(move || {
        start.recv().unwrap();
        std::thread::sleep(Duration::from_millis(30));
        assert!(matches!(commands.recv(), Ok(Control::Clear)));
        let stop = commands.recv_timeout(Duration::from_secs(1));
        done.send(matches!(stop, Ok(Control::Shutdown))).unwrap();
    });
    let handle = Wide {
        ctl,
        data_tx: bounded(1).0,
        pool_rx: bounded(1).1,
        cfg: WideConfig::default(),
        counters: Default::default(),
        status: Default::default(),
        next_id: AtomicU64::new(1),
        thread: Some(reader),
    };
    assert!(!handle.clear(), "ordinary requests must still reject a full queue");
    ready.send(()).unwrap();
    drop(handle);
    assert!(result.recv().unwrap(), "lost stop request before join");
}
