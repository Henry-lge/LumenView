use super::*;

const HEAD: &str = r##"# Anything before it is fine.
# /// lumenview
# {"id": "test", "title": "Test", "version": "1.0", "rights": ["candles", "trades"],
#  "inputs": [{"key": "length", "default": 2, "min": 1, "max": 9}]}
# ///
"##;

struct Setup {
    all: Plugins,
    dir: tempfile::TempDir,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    Setup { all: Plugins::new(Some(dir.path().to_owned())), dir }
}

fn work() -> Work {
    let list = vec![1.0, 2.0, 3.0, 4.0];
    Work {
        symbol: "EURUSD".into(),
        timeframe: "H1".into(),
        digits: 5,
        bars: Bars {
            time: vec![0, 1, 2, 3],
            open: list.clone(),
            high: list.clone(),
            low: list.clone(),
            close: list.clone(),
            volume: list,
        },
        inputs: Map::new(),
        trades: vec![json!({"profit": 5})],
    }
}

impl Setup {
    async fn on(&self, body: &str, rights: &[Right]) {
        let p = self.all.add(&format!("{HEAD}{body}")).unwrap();
        assert_eq!(p.state, State::Off);
        let p = self.all.turn_on("test", &p.hash.unwrap(), rights.to_vec()).await.unwrap();
        assert_eq!(p.state, State::On);
    }

    /// Runs the body of `calculate`.
    async fn run(&self, body: &str) -> Result<Outcome, Error> {
        let body: String = body.lines().map(|l| format!("    {l}\n")).collect();
        self.on(&format!("def calculate(bars, inputs):\n{body}"), &[Right::Candles]).await;
        self.all.run("test", work()).await
    }

    /// What an expression is inside, as text.
    async fn inside(&self, code: &str) -> String {
        let indented: String = code.lines().map(|l| format!("    {l}\n")).collect();
        let body = format!(
            "import os, socket, subprocess\ntry:\n{indented}    print('did it')\nexcept BaseException as e:\n    print(type(e).__name__)\nreturn {{}}"
        );
        match self.run(&body).await.unwrap() {
            Outcome::Drawn { notes, .. } => notes.trim().to_owned(),
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn draws_what_it_computes() {
    let s = setup();
    let body = "n = inputs['length']\nv = [None if i < n - 1 else sum(bars.close[i - n + 1:i + 1]) / n for i in range(len(bars))]\nprint('hi')\nreturn {'plots': [{'title': 'SMA', 'color': '#ff0000', 'values': v}], 'levels': [{'price': 2}]}";
    let Outcome::Drawn { drawn, notes } = s.run(body).await.unwrap() else { panic!() };
    assert_eq!(drawn.plots[0].values, [None, Some(1.5), Some(2.5), Some(3.5)]);
    assert_eq!((drawn.levels[0].price, notes.as_str()), (2.0, "hi\n"));

    let with = |length: Value| Work { inputs: Map::from_iter([("length".to_owned(), length)]), ..work() };
    let Outcome::Drawn { drawn, .. } = s.all.run("test", with(json!(1))).await.unwrap() else { panic!() };
    assert_eq!(drawn.plots[0].values[0], Some(1.0));
    for wrong in [json!(0), json!(10), json!("2"), Value::Null] {
        assert_eq!(s.all.run("test", with(wrong)).await, Err(Error::Input));
    }
}

#[tokio::test]
async fn a_card_holds_text_numbers_and_lines_and_only_if_it_was_announced() {
    let s = setup();
    let fine = "{'says': 'Calm', 'rows': [{'label': 'ATR', 'value': 1.5}, {'label': 'Way', 'value': '<b>up</b>', 'tone': 'up'}], 'lines': [{'title': 'x', 'values': [1, None, 2]}]}";
    assert_eq!(s.run(&format!("return {{'card': {fine}}}")).await, Err(Error::Answer));

    let head = HEAD.replace("\"inputs\"", "\"card\": true, \"draws\": false, \"inputs\"");
    let run = async |answer: &str| {
        let p = s.all.add(&format!("{head}def calculate(bars, inputs):\n    return {answer}\n")).unwrap();
        s.all.turn_on("test", &p.hash.unwrap(), vec![Right::Candles]).await.unwrap();
        s.all.run("test", work()).await
    };
    let Outcome::Drawn { drawn, .. } = run(&format!("{{'card': {fine}}}")).await.unwrap() else { panic!() };
    let card = drawn.card.unwrap();
    // It stays text. The page shows it as such.
    assert_eq!(card.rows[1].value, Cell::Text("<b>up</b>".into()));
    assert_eq!((card.rows[0].value.clone(), card.lines[0].values.len()), (Cell::Number(1.5), 3));
    for wrong in [
        "{'card': {'html': '<b>x</b>'}}",
        "{'card': {'rows': [{'label': 'x', 'value': 1, 'href': 'https://example.com'}]}}",
        "{'card': {'rows': [{'label': 'x', 'value': True}]}}",
        "{'card': {'rows': [{'label': 'x', 'value': 'y' * 41}]}}",
        "{'card': {'rows': [{'label': 'x', 'value': 1}] * 13}}",
        "{'card': {'says': 'x\\ny'}}",
        "{'card': {'says': 'a\\u202eb'}}",
        "{'card': {'lines': [{'title': 'x', 'values': [1]}]}}",
        "{'card': {'lines': [{'title': 'x', 'values': [1] * 501}]}}",
        "{'card': {'lines': [{'title': 'x', 'values': [1, 2], 'color': 'url(x)'}]}}",
        "{'levels': [{'price': 1}]}",
    ] {
        assert_eq!(run(wrong).await, Err(Error::Answer), "{wrong}");
    }
}

#[tokio::test]
async fn mistakes_have_a_line() {
    let s = setup();
    let failed = |o| match o {
        Ok(Outcome::Failed { message, line, .. }) => (message, line),
        other => panic!("{other:?}"),
    };
    assert_eq!(failed(s.run("x = 1\nreturn y").await), ("NameError: name 'y' is not defined".into(), 8));
    assert_eq!(failed(s.run("return (").await).1, 7);
    s.on("x = 1", &[Right::Candles]).await;
    assert_eq!(failed(s.all.run("test", work()).await), ("KeyError: 'calculate'".into(), 0));
}

#[tokio::test]
async fn nothing_that_cannot_be_drawn_gets_out() {
    let s = setup();
    for wrong in [
        "return {'plots': [{'title': 'x', 'values': [1]}]}",
        "return {'plots': [{'title': 'x', 'values': [1, 2, 3, 1e300]}]}",
        "return {'plots': [{'title': 'x', 'color': 'url(x)', 'values': [1, 2, 3, 4]}]}",
        "return {'plots': [{'title': 'x' * 81, 'values': [1, 2, 3, 4]}]}",
        "return {'orders': []}",
        "return {'levels': [{'price': i} for i in range(51)]}",
        "return None",
    ] {
        assert_eq!(s.run(wrong).await, Err(Error::Answer), "{wrong}");
    }
    let nan = s.run("return {'plots': [{'title': 'x', 'values': [float('nan'), float('inf'), 3, 4]}]}").await.unwrap();
    let Outcome::Drawn { drawn, .. } = nan else { panic!() };
    assert_eq!(drawn.plots[0].values, [None, None, Some(3.0), Some(4.0)]);
}

#[tokio::test]
async fn it_reaches_nothing_of_this_computer() {
    let s = setup();
    let secret = s.dir.path().join("secret");
    fs::write(&secret, "x").unwrap();
    let home = std::env::var("HOME").unwrap();
    for (code, says) in [
        (format!("open({secret:?})"), "FileNotFoundError"),
        (format!("os.listdir({home:?})"), "FileNotFoundError"),
        ("os.listdir('/home')".into(), "FileNotFoundError"),
        ("open('/etc/passwd')".into(), "FileNotFoundError"),
        // Other processes, whose environment could tell a password.
        ("os.listdir('/proc')".into(), "FileNotFoundError"),
        ("open('/usr/lib/x', 'w')".into(), "OSError"),
        ("open('/x', 'w')".into(), "OSError"),
        ("socket.create_connection(('1.1.1.1', 53), 2)".into(), "OSError"),
        ("subprocess.run(['/usr/bin/true'])".into(), "BlockingIOError"),
        ("import resource; resource.setrlimit(resource.RLIMIT_AS, (-1, -1))".into(), "ValueError"),
        ("os.unshare(os.CLONE_NEWUSER)".into(), "OSError"),
    ] {
        assert_eq!(s.inside(&code).await, says, "{code}");
    }
    assert_eq!(s.inside("print(sorted(os.environ))").await, "['LANG', 'OPENBLAS_NUM_THREADS', 'PWD']\ndid it");
    let open = "def there(i):
    try: return bool(os.fstat(i))
    except OSError: return False
print([i for i in range(64) if there(i)])";
    assert_eq!(s.inside(open).await, "[0, 1, 2, 3]\ndid it", "3 is its own way to answer");
}

/// A server of this computer, such as the program itself, is out of reach too.
#[tokio::test]
async fn it_does_not_reach_the_program() {
    let s = setup();
    let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = here.local_addr().unwrap().port();
    assert_eq!(
        s.inside(&format!("socket.create_connection(('127.0.0.1', {port}), 2)")).await,
        "ConnectionRefusedError"
    );
}

#[tokio::test]
async fn it_cannot_use_up_the_computer() {
    let s = setup();
    assert_eq!(s.inside("bytearray(2 << 30)").await, "MemoryError");
    assert_eq!(s.inside("os.fork()").await, "BlockingIOError");
    assert_eq!(s.inside("open('/tmp/x', 'wb').write(b'x' * (20 << 20))").await, "OSError");
    let began = std::time::Instant::now();
    assert!(matches!(s.run("while True: pass").await, Err(Error::TooSlow | Error::Broken)));
    assert!(began.elapsed() < LIMIT + Duration::from_secs(3));
    // Straight past the answer of the fence.
    assert_eq!(s.run("import os\nwhile True: os.write(3, b'x' * 65536)").await, Err(Error::Broken));
    let Outcome::Drawn { notes, .. } = s.run("print('x' * 5_000_000)\nreturn {}").await.unwrap() else { panic!() };
    assert_eq!(notes.len(), 16 << 10);
    assert_eq!(s.run("import os\nos._exit(0)").await, Err(Error::Broken));
}

#[tokio::test]
async fn only_the_text_that_was_allowed_runs() {
    let s = setup();
    let source = format!("{HEAD}def calculate(bars, inputs): return {{}}\n");
    let p = s.all.add(&source).unwrap();
    assert_eq!(s.all.run("test", work()).await, Err(Error::Off));
    let seen = p.hash.unwrap();
    assert_eq!(s.all.turn_on("test", "other", vec![Right::Candles]).await, Err(Error::Changed));
    assert_eq!(s.all.turn_on("test", &seen, vec![]).await, Err(Error::Input));
    s.all.turn_on("test", &seen, vec![Right::Candles]).await.unwrap();
    assert!(s.all.run("test", work()).await.is_ok());

    // Written by something else than the program.
    let path = s.dir.path().join("plugins/test.py");
    fs::write(&path, format!("{source}#")).unwrap();
    assert_eq!(s.all.run("test", work()).await, Err(Error::Changed));
    assert_eq!(s.all.list().unwrap()[0].state, State::Changed);
    // The same text again, but added: that is a new decision.
    s.all.add(&source).unwrap();
    assert_eq!(s.all.run("test", work()).await, Err(Error::Off));
    // After a restart it stays on.
    s.all.turn_on("test", &seen, vec![Right::Candles]).await.unwrap();
    let again = Plugins::new(Some(s.dir.path().to_owned()));
    assert_eq!(again.list().unwrap()[0].state, State::On);
    again.turn_off("test").unwrap();
    assert_eq!(again.run("test", work()).await, Err(Error::Off));
    again.remove("test").unwrap();
    assert!(again.list().unwrap().is_empty());
    assert_eq!(again.remove("test"), Err(Error::NotFound));
}

#[tokio::test]
async fn trades_only_with_the_right_for_them() {
    let s = setup();
    let body = "def calculate(bars, inputs):\n    print(bars.trades)\n    return {}\n";
    let notes = async || match s.all.run("test", work()).await.unwrap() {
        Outcome::Drawn { notes, .. } => notes,
        other => panic!("{other:?}"),
    };
    s.on(body, &[Right::Candles]).await;
    assert_eq!(notes().await, "None\n");
    s.on(body, &[Right::Candles, Right::Trades]).await;
    assert_eq!(notes().await, "[{'profit': 5}]\n");
}

#[test]
fn a_plugin_says_what_it_is() {
    let s = setup();
    let with = |json: &str| s.all.add(&format!("# /// lumenview\n# {json}\n# ///\n"));
    let fine = r#"{"id": "a", "title": "A", "version": "1", "rights": ["candles"]}"#;
    assert_eq!(with(fine).unwrap().manifest.unwrap().title, "A");
    for wrong in [
        fine.replace("\"a\"", "\"../a\""),
        fine.replace("\"a\"", "\"\""),
        fine.replace("\"A\"", "\" \""),
        // Rights that this version cannot give.
        fine.replace("[\"candles\"]", "[\"candles\", \"internet\"]"),
        fine.replace("[\"candles\"]", "[]"),
        fine.replace("\"version\"", "\"orders\": true, \"version\""),
        "{".into(),
    ] {
        assert_eq!(with(&wrong), Err(Error::Manifest), "{wrong}");
    }
    assert_eq!(s.all.add("print(1)"), Err(Error::Manifest));
    assert_eq!(s.all.add(&"#".repeat(MAX_SOURCE + 1)), Err(Error::TooLarge));
}

#[cfg(unix)]
#[test]
fn links_lead_nowhere() {
    let s = setup();
    s.all.add(HEAD).unwrap();
    let path = s.dir.path().join("plugins/test.py");
    fs::rename(&path, s.dir.path().join("other.py")).unwrap();
    std::os::unix::fs::symlink(s.dir.path().join("other.py"), &path).unwrap();
    assert_eq!(s.all.read("test"), Err(Error::NotFound));
    assert_eq!(s.all.list().unwrap()[0].state, State::Unreadable);
}
