//! What a computer looks like to the task loop. `openuse-windows` implements
//! it for real; `fake` implements it for tests.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Window {
    pub title: String,
    /// The name shown to the user and to Claude, e.g. "Calculator".
    pub app: String,
    /// The program behind it, e.g. "calculatorapp": permissions are kept for this.
    pub identity: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    pub id: u32,
    pub role: String,
    pub name: String,
    pub value: Option<String>,
    pub enabled: bool,
    /// A password field: never read, never typed into.
    pub secure: bool,
    /// Text of the dialog it sits in: an OK button under "Delete the file?" deletes.
    pub dialog: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// One look at the computer.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub windows: Vec<Window>,
    pub front: Option<Window>,
    pub elements: Vec<Element>,
    pub truncated: bool,
    pub picture: Option<Picture>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
    Double,
}

pub trait Desktop {
    fn view(&mut self, with_picture: bool) -> Result<View, String>;
    /// Press a control of the last view.
    fn press(&mut self, element: u32, click: Click) -> Result<(), String>;
    /// Add text to a field of the last view; `replace` clears it first.
    fn type_into(&mut self, element: u32, text: &str, replace: bool) -> Result<(), String>;
    /// Type where the keyboard focus is.
    fn type_text(&mut self, text: &str) -> Result<(), String>;
    fn press_key(&mut self, chord: &str) -> Result<(), String>;
    /// Positive notches scroll down.
    fn scroll(&mut self, notches: i32) -> Result<(), String>;
    /// A point in the last picture.
    fn click_at(&mut self, x: u32, y: u32, click: Click) -> Result<(), String>;
    fn drag(&mut self, from: (u32, u32), to: (u32, u32)) -> Result<(), String>;
    /// Open an app, or bring its window to the front.
    fn open_app(&mut self, name: &str) -> Result<(), String>;
    fn open_link(&mut self, url: &str) -> Result<(), String>;
    /// Bring the window with this title to the front.
    fn switch_to(&mut self, title: &str) -> Result<(), String>;
    /// Let go of every key and button.
    fn release(&mut self) {}
}
