use laravel::foundation::ApplicationBuilder;
use laravel::{Application, inertia, model};

use crate::cache::{self, CacheClient};
use crate::config::mode::AppMode;
use crate::http::member::{SessionRefused, SignInRequired, drop_refused_session, render_cache_error};
use crate::http::middleware::{
    HandleInertiaRequests, content_security_policy, example_middleware, static_content_security_policy,
};
use crate::models::User;
use crate::routes;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_services(|app| {
            app.singleton::<CacheClient, _, _>(async |app| cache::from_mode(app.config().section::<AppMode>()));
        })
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_middleware(|middleware, _| {
            middleware.append(static_content_security_policy).web(|web| {
                web.append(content_security_policy)
                    .append(inertia::middleware(HandleInertiaRequests))
                    .append(example_middleware);
            });
        })
        .with_errors(|errors, _| {
            errors.dont_report::<SignInRequired>().dont_report::<SessionRefused>();
            errors.render(|error: &SignInRequired, request, _status| Some(error.render(request)));
            errors.render(|_: &SessionRefused, request, _status| Some(drop_refused_session(request).render(request)));
            errors.render(|error: &cache::Error, request, _status| render_cache_error(error, request));
        })
}

pub fn create() -> Application {
    configure().create()
}
