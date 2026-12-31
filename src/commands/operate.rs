//! Running the bot: reload and diagnostics.

use himeko_core::policy::Feature;

use super::run;
use crate::call::{Answer, Call, Failure, Reply};
use crate::registry::Spec;

pub const COMMANDS: &[Spec] = &[
    Spec::new(
        "reload",
        Feature::Administration,
        "Nạp lại cấu hình, từ điển và quyền",
        "Load configuration, dictionary and rules again",
        run!(reload),
    )
    .owner()
    .changes(),
    Spec::new(
        "diagnostics",
        Feature::Administration,
        "Tình trạng của bot",
        "The state of the bot",
        run!(diagnostics),
    )
    .owner(),
];

async fn reload(call: &Call) -> Answer {
    match crate::reload::reload(&call.app, call.locale).await {
        Ok(report) => Ok(Reply::text(report)),
        // The message never holds a value from the file.
        Err(error) => Err(Failure::refuse(format!(
            "{} {error}",
            call.say(
                "Không nạp lại; bản đang chạy giữ nguyên:",
                "Nothing was reloaded, the running state is unchanged:"
            )
        ))),
    }
}

async fn diagnostics(call: &Call) -> Answer {
    Ok(Reply::text(
        crate::diagnostics::report(&call.app, call.context.shard_id, call.locale).await?,
    ))
}
