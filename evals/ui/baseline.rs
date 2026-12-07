use slabs_html::{Page, html};
fn main() {
    let _task = "TASK";
    let mode = std::env::args().nth(1).unwrap_or_else(|| "page".into());
    let body = if mode == "page" {
        html! { main { h1 { "UI task" } } }
    } else {
        html! {}
    };
    let styles = vec!["/assets/app.css".to_string()];
    let scripts = vec!["/assets/app.js".to_string()];
    if mode == "page" {
        print!(
            "{}",
            Page::bare("UI task", body)
                .stylesheets(&styles)
                .scripts(&scripts)
                .render()
                .into_string()
        );
    } else {
        print!("{}", body.into_string());
    }
}
