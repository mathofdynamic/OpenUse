//! Works in a real Notepad, so it only runs where the desktop can be given to
//! it: OPENUSE_DESKTOP_TEST=1.
#![cfg(windows)]

use openuse_core::desktop::{Click, Desktop, View};
use openuse_windows::{WinDesktop, apps, stop::StopKeys, system};

fn editor(view: &View) -> openuse_core::desktop::Element {
    view.elements.iter().find(|e| e.role == "document" || e.role == "field").cloned().unwrap_or_else(|| panic!("no editor: {:#?}", view))
}

#[test]
fn works_in_a_real_notepad() {
    if std::env::var("OPENUSE_DESKTOP_TEST").as_deref() != Ok("1") {
        return;
    }
    println!("build {}, transparency {}, accent {:?}", system::build(), system::transparency(), system::accent_shades());
    let _stop = StopKeys::listen(|| {}).expect("the Esc stop works");
    let mut d = WinDesktop::new().expect("the controller starts");
    d.forget_target();
    let started = std::time::Instant::now();
    d.open_app("Notepad").expect("Notepad opens");
    println!("opened in {:?}", started.elapsed());

    let view = d.view(true).unwrap();
    println!(
        "front: {:?}\n{} controls, picture: {:?}",
        view.front,
        view.elements.len(),
        view.picture.as_ref().map(|p| (p.width, p.height, p.jpeg.len()))
    );
    assert_eq!(view.front.as_ref().unwrap().app, "Notepad");
    let e = editor(&view);
    let started = std::time::Instant::now();
    d.type_into(e.id, "Hello سلام 123\nsecond", false).expect("typing works");
    println!("typed in {:?}", started.elapsed());
    std::thread::sleep(std::time::Duration::from_millis(200));
    let started = std::time::Instant::now();
    let view = d.view(false).unwrap();
    println!("looked in {:?}", started.elapsed());
    let text = editor(&view).value.unwrap_or_default();
    assert!(text.contains("Hello سلام 123") && text.contains("second"), "{text:?}");

    d.type_into(editor(&view).id, "replaced", true).expect("replacing works");
    std::thread::sleep(std::time::Duration::from_millis(200));
    let view = d.view(false).unwrap();
    assert_eq!(editor(&view).value.unwrap_or_default().trim(), "replaced");

    d.press_key("CTRL+Z").expect("keys work");
    d.scroll(2).expect("scrolling works");
    let menu = view.elements.iter().find(|e| e.role == "menuitem" && e.name.starts_with("File")).expect("a File menu");
    d.press(menu.id, Click::Left).expect("menus open");
    std::thread::sleep(std::time::Duration::from_millis(500));
    let opened = d.view(false).unwrap();
    let names: Vec<&str> = opened.elements.iter().map(|e| e.name.as_str()).collect();
    assert!(names.iter().any(|n| n.starts_with("Save")), "the open menu is listed: {names:?}");
    d.press_key("ESC").unwrap();
    assert!(d.switch_to("no such window").is_err());
    assert!(d.open_app("surely not installed").is_err());
    assert!(d.open_app("PowerShell").is_err(), "command lines stay closed");
    assert!(apps::find("notepad").is_some());
}
