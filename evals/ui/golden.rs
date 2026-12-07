use slabs_html::{Markup, Page, html};
fn form(invalid: bool) -> Markup {
    html! {
        form id="item-form" action="/save" method="post" {
            label for="title" { "Title" }
            input id="title" name="title" required aria-invalid=[invalid.then_some("true")]
                aria-describedby=[invalid.then_some("title-error")];
            @if invalid { p id="title-error" role="alert" { "Enter a title." } }
            button type="submit" { "Save" }
        }
    }
}
fn main() {
    let task = "TASK";
    let mode = std::env::args().nth(1).unwrap_or_else(|| "page".into());
    let body = match mode.as_str() {
        "form-error" => form(true),
        "form-success" => html! { p id="saved" role="status" { "Saved" } },
        "live-item" => html! { li id="item-new" { "New item" } },
        _ => html! {
            main id="main" {
                h1 { "UI task" }
                @match task {
                    "dialog" => {
                        button id="open-dialog" type="button" { "Delete item" }
                        dialog id="confirm-dialog" aria-labelledby="dialog-title" {
                            h2 id="dialog-title" { "Delete this item?" }
                            p { "This action cannot be undone." }
                            form method="dialog" { button id="cancel-dialog" autofocus { "Cancel" } }
                        }
                    },
                    "form" => { div id="form-region" { (form(false)) } },
                    "navigation" => {
                        button id="nav-toggle" type="button" aria-controls="site-nav" hidden { "Menu" }
                        nav id="site-nav" aria-label="Site" {
                            a href="#main" { "Overview" }
                            a href="#main" { "Account settings" }
                        }
                    },
                    "live" => {
                        label for="draft" { "Draft" }
                        input id="draft" name="draft";
                        ul id="items" { li id="item-initial" { "Initial item" } }
                        p id="updates-status" role="status" aria-live="polite" aria-atomic="true" {}
                        a href="/" { "Reload items" }
                    },
                    _ => {},
                }
            }
        },
    };
    if mode == "page" {
        let styles = vec!["/assets/app.css".to_string()];
        let scripts = vec!["/assets/app.js".to_string()];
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
