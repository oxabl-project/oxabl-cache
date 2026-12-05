use laravel::foundation::ApplicationBuilder;
use laravel::validation::PasswordRule;
use laravel::{Application, inertia};

use crate::cache::{self, CacheClient, Provisioning};
use crate::config::mode::AppMode;
use crate::http::member::{SessionRefused, SignInRequired, drop_refused_session, render_cache_error};
use crate::http::middleware::{
    HandleInertiaRequests, content_security_policy, example_middleware, static_content_security_policy,
};
use crate::{hosted, operator, routes};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_schema(laravel::db::schema!("database/schema"))
        .with_services(|app| {
            app.singleton::<CacheClient, _, _>(async |app| cache::from_mode(app.config().section::<AppMode>()));
            app.singleton::<Provisioning, _, _>(async |app| {
                Ok(Provisioning::from_mode(app.config().section::<AppMode>()))
            });
            app.instance(PasswordRule::min(12).max(72));
        })
        .with_auth(|auth, config| {
            if config.section::<AppMode>().hosted {
                hosted::register_auth(auth);
            }
        })
        .with_routing(|routing, config| {
            routing
                .web(routes::web::routes)
                .channels(routes::channels::routes)
                .health("/up");
            // In the hosted service the member's pages are each organization's, under
            // `/orgs/{org}`, and the root has none.
            if config.section::<AppMode>().hosted {
                routing.web(hosted::routes).routes(hosted::hook_routes);
            } else {
                routing.web(routes::web::member_routes);
            }
            // The operator console, in either mode; off, its paths are the 404 fallback.
            match (
                config.section::<AppMode>().operator_console,
                config.section::<AppMode>().hosted,
            ) {
                (true, true) => routing.web(operator::hosted_routes),
                (true, false) => routing.web(operator::self_hosted_routes),
                (false, _) => routing,
            };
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
            // A flow client's secret goes to the cache server only: never old input in the session.
            errors.dont_flash(crate::http::handlers::sign_in_clients::SECRET_FIELDS);
            // A second factor's code is never old input either.
            errors.dont_flash(["code"]);
            errors.render(|error: &SignInRequired, request, _status| Some(error.render(request)));
            errors.render(|_: &SessionRefused, request, _status| Some(drop_refused_session(request).render(request)));
            errors.render(|error: &cache::Error, request, _status| render_cache_error(error, request));
            errors.render(|error: &operator::TwoFactorRequired, request, status| error.render(request, status));
        })
}

pub fn create() -> Application {
    configure().create()
}
