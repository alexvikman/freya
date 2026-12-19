//! Updates: Freya's own.

use super::*;

pub(super) fn bind(b: &Binder) {
    b.bind(
        "Updates",
        "check",
        Box::new(|app, _| app.updater.check(true, None)),
    );
    b.bind(
        "Updates",
        "install",
        Box::new(|app, _| app.updater.install()),
    );
    b.bind("Updates", "later", Box::new(|app, _| app.updater.later()));
    b.bind(
        "Updates",
        "skip",
        Box::new(|app, _| {
            if let update::State::Available(release) = app.updater.state() {
                app.settings.skipped_update = Some(release.display_version());
            }
            app.updater.later();
        }),
    );
    b.bind(
        "Updates",
        "set-check-automatically",
        Box::new(|app, args| {
            if let Some(Value::Bool(on)) = args.first() {
                app.settings.check_for_updates = *on;
            }
        }),
    );
    b.bind(
        "Updates",
        "set-channel",
        Box::new(|app, args| {
            let channel = update::UpdateChannel::from_name(&text_arg(args, 0));
            app.settings.update_channel = channel.as_str().to_owned();
            app.settings.skipped_update = None;
            app.updater.set_channel(channel);
            app.updater.check(true, None);
        }),
    );
}
