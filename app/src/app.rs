use laravel::foundation::ApplicationBuilder;
use laravel::{Application, inertia, model};

use crate::cache::{self, CacheClient};
use crate::config::mode::AppMode;
use crate::http::envelope;
use crate::http::middleware::{
    HandleInertiaRequests, content_security_policy, example_middleware, static_content_security_policy,
};
use crate::models::User;
use crate::routes;
use crate::services::caches::{self, CacheConfig};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_services(|app| {
            app.singleton(async |app| caches::open(app.config().section::<CacheConfig>(), &app.config().app.url));
            app.singleton::<CacheClient, _, _>(async |app| cache::from_mode(app.config().section::<AppMode>()));
        })
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .api_prefix("/v1")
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
            errors.render(|error: &oxabl_cache_core::Error, request, _status| {
                request.path().starts_with("/v1/").then(|| envelope::render(error))
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
