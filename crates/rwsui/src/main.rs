//! rWSIUI application entry point.

fn main() -> anyhow::Result<()> {
    let mut app = rwsui_core::app::Application::new()?;
    let result = app.run();
    // Ordered teardown regardless of loop outcome.
    app.shutdown();
    result
}
