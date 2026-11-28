//! State for the workspace spaces (channels, dash, fuel, timer, settings). Everything slow runs
//! on background threads and lands through `poll`.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use rune::{Latest, TextEdit, Waker};

use crate::work::{self, Board, Fuel, Member, Task};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Space {
    Code,
    Channels,
    Dash,
    Fuel,
    Timer,
    Settings,
}

impl Space {
    pub fn id(self) -> &'static str {
        match self {
            Space::Code => "code",
            Space::Channels => "channels",
            Space::Dash => "dash",
            Space::Fuel => "fuel",
            Space::Timer => "timer",
            Space::Settings => "settings",
        }
    }

    pub fn parse(s: &str) -> Space {
        [Space::Channels, Space::Dash, Space::Fuel, Space::Timer, Space::Settings].into_iter().find(|x| x.id() == s).unwrap_or(Space::Code)
    }
}

type AgentDone = (String, i64, Result<String, String>);

pub struct Ws {
    pub space: Space,
    pub board: Board,
    pub channel: Option<i64>,
    pub board_load: Latest<Board>,
    pub board_at: Instant,
    pub draft: TextEdit,
    pub running: Vec<(String, i64)>,
    done_tx: Sender<AgentDone>,
    done_rx: Receiver<AgentDone>,
    waker: Option<Waker>,
    pub tasks: Vec<Task>,
    pub archive: bool,
    pub task_load: Latest<Result<Vec<Task>, String>>,
    pub task_job: Latest<Result<String, String>>,
    pub task_search: TextEdit,
    pub task_title: TextEdit,
    pub task_group: &'static str,
    pub task_kind: &'static str,
    pub group_filter: Option<&'static str>,
    pub open_task: Option<u32>,
    pub fuel: Fuel,
    pub fuel_hours: i64,
    pub fuel_load: Latest<Fuel>,
    pub timer_minutes: u64,
    pub timer_end: Option<Instant>,
    pub timer_left: Duration,
    pub timer_done: u32,
    pub agent: Option<String>,
    pub a_handle: TextEdit,
    pub a_display: TextEdit,
    pub a_model: TextEdit,
    pub a_dir: TextEdit,
    pub a_persona: TextEdit,
    pub note: String,
}

impl Default for Ws {
    fn default() -> Self {
        let (done_tx, done_rx) = channel();
        Ws {
            space: Space::Code,
            board: Board::default(),
            channel: None,
            board_load: Latest::default(),
            board_at: Instant::now(),
            draft: TextEdit::new(""),
            running: vec![],
            done_tx,
            done_rx,
            waker: None,
            tasks: vec![],
            archive: false,
            task_load: Latest::default(),
            task_job: Latest::default(),
            task_search: TextEdit::new(""),
            task_title: TextEdit::new(""),
            task_group: "office",
            task_kind: "anytime",
            group_filter: None,
            open_task: None,
            fuel: Fuel::default(),
            fuel_hours: 24,
            fuel_load: Latest::default(),
            timer_minutes: 25,
            timer_end: None,
            timer_left: Duration::from_secs(25 * 60),
            timer_done: 0,
            agent: None,
            a_handle: TextEdit::new(""),
            a_display: TextEdit::new(""),
            a_model: TextEdit::new("inkling-gpu4/inkling-2-mini"),
            a_dir: TextEdit::new(""),
            a_persona: TextEdit::new(""),
            note: String::new(),
        }
    }
}

impl Ws {
    pub fn set_waker(&mut self, waker: Waker) {
        self.board_load.set_waker(waker.clone());
        self.task_load.set_waker(waker.clone());
        self.task_job.set_waker(waker.clone());
        self.fuel_load.set_waker(waker.clone());
        self.waker = Some(waker.clone());
        // One heartbeat for live channels and the timer; poll decides whether anything is due.
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            waker();
        });
        self.reload_board();
    }

    pub fn go(&mut self, space: Space) {
        self.space = space;
        match space {
            Space::Channels | Space::Settings => self.reload_board(),
            Space::Dash if self.tasks.is_empty() => self.reload_tasks(),
            Space::Fuel => self.reload_fuel(),
            _ => {}
        }
    }

    pub fn reload_board(&mut self) {
        self.board_at = Instant::now();
        self.board_load.request(self.channel, work::load_board);
    }

    pub fn open_channel(&mut self, id: i64) {
        self.space = Space::Channels;
        self.channel = Some(id);
        self.board.messages.clear();
        self.reload_board();
    }

    pub fn current_channel(&self) -> Option<&work::Channel> {
        self.board.channels.iter().find(|c| Some(c.id) == self.channel)
    }

    /// Posts the draft and wakes the agents it addresses.
    pub fn send(&mut self) {
        let body = self.draft.text.trim().to_string();
        let Some(ch) = self.current_channel().cloned() else { return };
        if body.is_empty() {
            return;
        }
        if let Err(e) = work::post(ch.id, work::HUMAN, &body) {
            self.note = e;
            return;
        }
        self.draft.clear();
        if !work::board_service_up() {
            for handle in work::targets(&self.board, &ch, &body) {
                self.start_agent(handle, ch.id);
            }
        }
        self.reload_board();
    }

    fn start_agent(&mut self, handle: String, channel: i64) {
        if self.running.contains(&(handle.clone(), channel)) {
            return;
        }
        self.running.push((handle.clone(), channel));
        let (tx, waker) = (self.done_tx.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let r = work::run_agent(&handle, channel);
            let _ = tx.send((handle, channel, r));
            if let Some(w) = waker {
                w();
            }
        });
    }

    pub fn reload_tasks(&mut self) {
        self.task_load.request(self.archive, work::tasks);
    }

    pub fn add_task(&mut self) {
        let title = self.task_title.text.trim().to_string();
        if title.is_empty() {
            return;
        }
        self.task_title.clear();
        let (g, k) = (self.task_group, self.task_kind);
        self.task_job.request(title, move |t| work::add_task(&t, g, k));
    }

    pub fn toggle_task(&mut self, id: u32) {
        let archive = self.archive;
        self.tasks.retain(|t| t.id != id);
        self.task_job.request(id, move |id| if archive { work::restore_task(id) } else { work::archive_task(id) });
    }

    pub fn reload_fuel(&mut self) {
        self.fuel_load.request(self.fuel_hours, work::fuel);
    }

    pub fn timer_remaining(&self) -> Duration {
        match self.timer_end {
            Some(end) => end.saturating_duration_since(Instant::now()),
            None => self.timer_left,
        }
    }

    pub fn timer_toggle(&mut self) {
        match self.timer_end.take() {
            Some(end) => self.timer_left = end.saturating_duration_since(Instant::now()),
            None => self.timer_end = Some(Instant::now() + self.timer_left),
        }
    }

    pub fn timer_set(&mut self, minutes: u64) {
        self.timer_minutes = minutes;
        self.timer_end = None;
        self.timer_left = Duration::from_secs(minutes * 60);
    }

    pub fn edit_agent(&mut self, m: Option<Member>) {
        let m = m.unwrap_or(Member { model: "inkling-gpu4/inkling-2-mini".into(), ..Member::default() });
        self.agent = Some(m.handle.clone());
        self.a_handle = TextEdit::new(&m.handle);
        self.a_display = TextEdit::new(&m.display);
        self.a_model = TextEdit::new(&m.model);
        self.a_dir = TextEdit::new(&m.directory);
        self.a_persona = TextEdit::new(&m.persona);
    }

    pub fn save_agent(&mut self) {
        let handle = self.a_handle.text.trim().to_lowercase();
        if !work::valid_handle(&handle) {
            self.note = "Handle: 2-32 chars, a-z 0-9 - _, starting with a letter".into();
            return;
        }
        let display = Some(self.a_display.text.trim().to_string()).filter(|d| !d.is_empty()).unwrap_or_else(|| {
            let mut c = handle.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        });
        let m = Member {
            handle: handle.clone(),
            kind: "agent".into(),
            display,
            persona: self.a_persona.text.trim().to_string(),
            model: self.a_model.text.trim().to_string(),
            directory: self.a_dir.text.trim().to_string(),
        };
        match work::save_agent(&m) {
            Ok(()) => {
                self.note = format!("Saved @{handle}; tag it in any channel");
                self.agent = None;
                self.reload_board();
            }
            Err(e) => self.note = e,
        }
    }

    /// Lands background results; true when the view changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(b) = self.board_load.take() {
            if let Some(e) = &b.error {
                self.note = e.clone();
            }
            if self.channel.is_none() {
                self.channel = b.channels.iter().find(|c| c.name == "general").or(b.channels.first()).map(|c| c.id);
                if self.channel.is_some() {
                    self.reload_board();
                }
            }
            if b.channels != self.board.channels || b.messages != self.board.messages || b.members != self.board.members {
                self.board = b;
                changed = true;
            }
        }
        while let Ok((handle, ch, r)) = self.done_rx.try_recv() {
            self.running.retain(|x| *x != (handle.clone(), ch));
            if let Err(e) = r {
                let _ = work::post(ch, &handle, &format!("⚠️ my turn failed: {e}"));
            }
            self.reload_board();
            changed = true;
        }
        if let Some(r) = self.task_load.take() {
            match r {
                Ok(t) => self.tasks = t,
                Err(e) => self.note = e,
            }
            changed = true;
        }
        if let Some(r) = self.task_job.take() {
            if let Err(e) = r {
                self.note = e;
            }
            self.reload_tasks();
            changed = true;
        }
        if let Some(f) = self.fuel_load.take() {
            self.fuel = f;
            changed = true;
        }
        let live = matches!(self.space, Space::Channels) || !self.running.is_empty();
        if live && !self.board_load.is_pending() && self.board_at.elapsed() > Duration::from_secs(3) {
            self.reload_board();
        }
        if let Some(end) = self.timer_end {
            if Instant::now() >= end {
                self.timer_end = None;
                self.timer_left = Duration::from_secs(self.timer_minutes * 60);
                self.timer_done += 1;
                self.note = "Focus block done".into();
                let _ = std::process::Command::new("notify-send").args(["Lumo", "Focus block done"]).spawn();
            }
            changed |= self.space == Space::Timer;
        }
        changed
    }
}
