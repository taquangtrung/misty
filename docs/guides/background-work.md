# Work in the background

An app's callbacks run on the thread that draws. One that reads a large file or waits for a server freezes the window until it returns, so work that may take longer than a frame belongs on another thread. The other thread never touches the app's state: it sends back an `Update`, a closure misty runs on the state between two frames, and then redraws.

## One job at a time

`Jobs` is a small pool of threads. `App::start` hands the app a `Waker`, which the pool uses to send results back:

```rust
use std::path::PathBuf;
use std::{env, fs};

use misty::testing::TreeWindow;
use misty::view::{button, column, text};
use misty::{App, Element, JobHandle, Jobs, Theme, Update, Waker, WindowId};

/// The threads that read files.
const WORKERS: usize = 2;

struct Reader {
    /// The threads, once the app has started.
    jobs: Option<Jobs<Update<Self>>>,
    path: PathBuf,
    /// The file being read; dropping it cancels the read.
    reading: Option<JobHandle>,
    status: String,
    theme: Theme,
}

impl Reader {
    fn open(&mut self) {
        let Some(jobs) = &self.jobs else { return };
        let path = self.path.clone();
        self.status = "Reading".to_owned();
        self.reading = Some(jobs.spawn(move || {
            // On a worker thread: only what was moved in is at hand.
            let read = fs::read_to_string(&path);
            Box::new(move |app: &mut Self| app.show(read))
        }));
    }

    fn show(&mut self, read: std::io::Result<String>) {
        self.reading = None;
        self.status = match read {
            Ok(content) => format!("{} lines", content.lines().count()),
            Err(error) => format!("Could not read it: {error}"),
        };
    }
}

impl App for Reader {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        column([
            button("Open").on_click(Self::open).into(),
            text(&*self.status).into(),
        ])
    }

    fn start(&mut self, waker: Waker<Update<Self>>) {
        self.jobs = Some(Jobs::new(waker, WORKERS));
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// In a test, `deliver` runs the updates that have arrived.
let path = env::temp_dir().join(format!("misty-guide-{}.txt", std::process::id()));
fs::write(&path, "one\ntwo\n").expect("a file to read");
let reader = Reader {
    jobs: None,
    path: path.clone(),
    reading: None,
    status: String::new(),
    theme: Theme::dark(),
};
let mut window = TreeWindow::new(reader, "Reader", 400, 200);
window.click(misty::accesskit::Role::Button, "Open");
while window.deliver() == 0 {
    std::thread::yield_now();
}
assert_eq!(window.app().status, "2 lines");
fs::remove_file(path).expect("the file is still there");
```

Keep the `JobHandle` for as long as the result is wanted. Dropping it cancels the job: replacing the handle when the user opens another file means the older file's text can never arrive late and overwrite the newer one. `JobHandle::detach` lets a job finish whatever happens, for a save.

## A thread of your own

For something that keeps sending (a socket, a folder watched for changes, a clock), start a thread and give it a clone of the waker. `Waker::send` fails once the app has quit, which is the thread's sign to stop:

```rust
use std::sync::mpsc::Receiver;
use std::thread;

use misty::{Update, Waker};

struct Chat {
    messages: Vec<String>,
}

fn listen(waker: Waker<Update<Chat>>, incoming: Receiver<String>) {
    thread::spawn(move || {
        for message in incoming {
            let update: Update<Chat> = Box::new(move |chat| chat.messages.push(message));
            if waker.send(update).is_err() {
                return;
            }
        }
    });
}
```

Send what changed in one update rather than one for every line: each wakes the app and draws a frame.

An async runtime works the same way. Run it on threads of its own, and have its tasks send through a clone of the waker.

## Timers

A timer needs no thread. `App::about_to_wait` returns when it next wants to be called, and `Deadlines` keeps several timers apart:

```rust
use std::time::{Duration, Instant};

use misty::testing::TreeWindow;
use misty::view::text;
use misty::{App, AppCx, Element, Theme, WindowId};

/// How long after the last change the notes are saved.
const AUTOSAVE: Duration = Duration::from_secs(2);

struct Notes {
    /// When the change waiting to be saved is due.
    save_at: Option<Instant>,
    saves: usize,
    theme: Theme,
}

impl App for Notes {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        text("Notes").into()
    }

    fn about_to_wait(&mut self, now: Instant, _cx: &mut AppCx<'_>) -> Option<Instant> {
        if self.save_at.is_some_and(|due| due <= now) {
            self.save_at = None;
            self.saves += 1;
        }
        self.save_at
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// A test moves the clock itself, so it never sleeps.
let notes = Notes { save_at: None, saves: 0, theme: Theme::dark() };
let mut window = TreeWindow::new(notes, "Notes", 400, 200);
let due = window.now() + AUTOSAVE;
window.update(|app| app.save_at = Some(due));
window.advance(Duration::from_secs(1));
assert_eq!(window.app().saves, 0);
window.advance(Duration::from_secs(1));
assert_eq!(window.app().saves, 1);
```

## When something does hang

misty logs an error when a callback has run for five seconds; `App::hang_watch` changes the limit or where the report goes. A panic in a callback or an update is caught and passed to `App::on_panic`, and the app carries on.
