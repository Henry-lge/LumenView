//! How long the end of the program takes while something waits for the network.
//! The other side takes every connection and never says a word. What is being
//! written or sent has to get to its end, however long that takes.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use lumenview::calendar::{Calendar, Source};
use lumenview::notify::{Alarm, Notifier};
use lumenview_api::Tick;
use lumenview_archive::Archive;
use lumenview_core::{App, Options, Simulator};
use lumenview_feeds::capital::Address;
use lumenview_feeds::{Hub, Id, Locked, Secret, Vault};
use lv_mt5::{Directory, DirectoryIdentity, Key, Roots};
use mt5_sim::{Config, LoginMode, Server as Broker};
use tokio::runtime::{Builder, Runtime};

/// [`lumenview::end`] gives a blocked thread one second.
const LONGEST: Duration = Duration::from_millis(2500);

/// Longer than [`LONGEST`].
const SLOW: Duration = Duration::from_secs(4);

/// What has to be finished counts for the whole program, so one test at a time.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells whenever somebody has said something.
fn silent() -> (String, mpsc::Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (heard, hears) = mpsc::channel();
    std::thread::spawn(move || {
        let mut open = vec![];
        for mut socket in listener.incoming().flatten() {
            let _ = socket.read(&mut [0; 100]);
            let _ = heard.send(());
            open.push(socket);
        }
    });
    (address, hears)
}

fn runtime() -> Runtime {
    Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

fn app(runtime: &Runtime, address: String) -> App {
    let _guard = runtime.enter();
    let simulator = Some(Simulator { server: "Sim-Demo".into(), address });
    App::new(Options { simulator, ..Options::default() }).unwrap()
}

fn ends(what: &str, runtime: Runtime, app: Option<&App>) {
    let start = Instant::now();
    lumenview::end(runtime, app);
    let took = start.elapsed();
    println!("{what}: {took:?}");
    assert!(took < LONGEST, "{what}: {took:?}");
}

#[test]
fn a_page_that_never_answers_does_not_hold_the_end_up() {
    let _one = alone();
    let ((address, hears), runtime) = (silent(), runtime());
    let calendar = Calendar::open(None, Some(format!("http://{address}/")));
    assert!(calendar.choose(Some(Source::ForexFactory)));
    runtime.spawn(async move { calendar.view().await });
    hears.recv_timeout(Duration::from_secs(10)).unwrap();
    ends("a page", runtime, None);
}

#[test]
fn neither_does_a_broker_that_never_answers() {
    let _one = alone();
    let ((address, hears), runtime) = (silent(), runtime());
    let app = app(&runtime, address);
    let login = app.clone();
    runtime.spawn(async move { login.login("Sim-Demo", 1000, String::from("simulation").into()).await });
    hears.recv_timeout(Duration::from_secs(10)).unwrap();
    app.logout();
    ends("a login", runtime, Some(&app));
}

#[test]
fn neither_does_a_connection_that_is_open_or_comes_back() {
    let _one = alone();
    for down in [false, true] {
        let (runtime, others) = (runtime(), runtime());
        let broker = others.block_on(Broker::start(Config::demo(1000, "simulation"))).unwrap();
        let app = app(&runtime, broker.addr());
        runtime.block_on(async {
            let login = || app.login("Sim-Demo", 1000, String::from("simulation").into());
            if let Err(lumenview_core::Error::Certificate(c)) = login().await {
                app.trust("Sim-Demo", &c.sha256).unwrap();
                login().await.unwrap();
            }
            if down {
                broker.set_login(LoginMode::HangUp);
                broker.drop_connections();
                tokio::time::sleep(Duration::from_millis(1500)).await;
            }
        });
        app.logout();
        ends(if down { "coming back" } else { "online" }, runtime, Some(&app));
        drop((broker, others));
    }
}

#[test]
fn neither_does_a_search_for_a_broker_that_nobody_answers() {
    let _one = alone();
    let ((address, hears), runtime) = (silent(), runtime());
    let identity = DirectoryIdentity { key: Key::new([1; 32]), user_agent: "Invented/1.0".into() };
    let directory = Directory::with_endpoint(identity, &format!("https://{address}/"), &Roots::Public).unwrap();
    runtime.spawn(async move { directory.search("Broker").await.map(|_| ()) });
    hears.recv_timeout(Duration::from_secs(10)).unwrap();
    ends("a search", runtime, None);
}

/// The system looks a name up on a thread of the runtime, and cannot be stopped.
/// Here a thread that sleeps takes its place.
#[test]
fn neither_does_the_lookup_of_a_name() {
    let _one = alone();
    let (runtime, (begins, begun)) = (runtime(), mpsc::channel());
    runtime.spawn_blocking(move || {
        begins.send(()).unwrap();
        std::thread::sleep(Duration::from_secs(20));
    });
    begun.recv().unwrap();
    ends("a lookup", runtime, None);
}

#[test]
fn a_message_that_is_being_sent_still_arrives() {
    let _one = alone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (heard, hears) = mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let answered = done.clone();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        heard.send(()).unwrap();
        std::thread::sleep(SLOW);
        let mut read = [0; 4096];
        let n = socket.read(&mut read).unwrap();
        assert!(String::from_utf8_lossy(&read[..n]).starts_with("POST /hook"));
        let sent = socket.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").is_ok();
        // The program is still there and reads the answer.
        answered.store(sent, Ordering::SeqCst);
        let _ = socket.read(&mut read);
    });
    let runtime = runtime();
    {
        let _guard = runtime.enter();
        let notifier = Notifier::open(None, None);
        notifier.add_webhook(&format!("http://{address}/hook")).unwrap();
        notifier.send(Alarm {
            symbol: "EURUSD".into(),
            from: "Price".into(),
            text: "1.1".into(),
            detail: None,
            timeframe: None,
            time: 1,
        });
    }
    hears.recv_timeout(Duration::from_secs(10)).unwrap();
    let start = Instant::now();
    lumenview::end(runtime, None);
    assert!(done.load(Ordering::SeqCst), "{:?}", start.elapsed());
}

/// A store that takes its time, as when the system asks the user first.
struct SlowVault {
    begins: Mutex<mpsc::Sender<()>>,
    done: Arc<AtomicBool>,
}

impl Vault for SlowVault {
    fn read(&self, _: Id) -> Result<Option<Secret>, Locked> {
        Ok(None)
    }

    fn write(&self, _: Id, _: &Secret) -> Result<(), Locked> {
        Ok(())
    }

    fn remove(&self, _: Id) -> Result<(), Locked> {
        self.begins.lock().unwrap().send(()).unwrap();
        std::thread::sleep(SLOW);
        self.done.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn the_store_for_keys_is_written_to_the_end() {
    let _one = alone();
    let (runtime, (begins, begun)) = (runtime(), mpsc::channel());
    let done = Arc::new(AtomicBool::new(false));
    let hub = Hub::new(Arc::new(SlowVault { begins: begins.into(), done: done.clone() }), Address::demo());
    runtime.spawn(async move { hub.remove().await });
    begun.recv_timeout(Duration::from_secs(10)).unwrap();
    lumenview::end(runtime, None);
    assert!(done.load(Ordering::SeqCst));
}

#[test]
fn what_was_recorded_gets_to_the_disk_while_a_request_hangs() {
    let _one = alone();
    let (runtime, dir) = (runtime(), tempfile::tempdir().unwrap());
    let app = {
        let _guard = runtime.enter();
        App::new(Options { config_dir: Some(dir.path().into()), ..Options::default() }).unwrap()
    };
    runtime.spawn_blocking(|| std::thread::sleep(Duration::from_secs(20)));
    let time = 1_798_646_312_000;
    app.archive().tick(
        "a",
        "EURUSD",
        5,
        Tick { time, at: time, bid: 1.1, ask: 1.2, last: None, volume: None, gap: None },
    );
    ends("recorded prices", runtime, Some(&app));
    // As another program would see it, while this one still has its own.
    let kept = Archive::open(Some(&dir.path().join("archive"))).ticks("a", "EURUSD", time - 1, time + 1, 10).unwrap();
    assert_eq!(kept.ticks.len(), 1);
}
