//! A machine's secrets, registry logins and variables. Which there are is in the
//! event stream. The value of a secret leaves the machine only when asked for.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use host::Machine;
use host::supplies::Supplies;
use quadlet::{Unit, refs};

use crate::App;
use crate::api::Json;
use crate::error::ApiError;
use crate::types::{ErrorCode, LogOut, Named, RegistryLogin, SecretValue, SetValue};
use crate::units::change;

/// Podman's own limit. It wants less than that.
const LARGEST_SECRET: usize = 512_000;

/// `POST /api/machines/{machine}/secrets`: a new one.
pub(crate) async fn add_secret(
    app: State<Arc<App>>,
    path: Path<String>,
    Json(new): Json<SetValue>,
) -> Result<StatusCode, ApiError> {
    if !is_secret_name(&new.name) {
        let message = format!(
            "\"{}\" can't be used as a name: use letters, digits, '_', '-' and '.'",
            new.name
        );
        return Err(ApiError::new(ErrorCode::BadRequest, message));
    }
    set_secret(app, path, new, false).await
}

/// `PUT /api/machines/{machine}/secrets`: another value. Containers get it when
/// they start the next time.
pub(crate) async fn replace_secret(
    app: State<Arc<App>>,
    path: Path<String>,
    Json(new): Json<SetValue>,
) -> Result<StatusCode, ApiError> {
    set_secret(app, path, new, true).await
}

async fn set_secret(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    SetValue { name, value }: SetValue,
    replace: bool,
) -> Result<StatusCode, ApiError> {
    let bad = |message: &str| Err(ApiError::new(ErrorCode::BadRequest, message));
    if value.is_empty() {
        return bad("a secret needs a value");
    }
    if value.len() >= LARGEST_SECRET {
        return bad("podman takes secrets of up to 512 kB");
    }
    if value.contains('\0') {
        return bad("the value has a zero byte in it");
    }
    let machine = app.machines.find(&id)?;
    let known = known(&machine)?;
    let there = known.secrets.iter().any(|s| s.name == name);
    if there && !replace {
        let message = format!("there is a secret called {name} already");
        return Err(ApiError::new(ErrorCode::Exists, message));
    }
    if replace && !there {
        return Err(no("secret", &name));
    }
    let what = if replace {
        "replace secret"
    } else {
        "add secret"
    };
    let subject = name.clone();
    let work = async move { Ok(machine.set_secret(&name, &value, replace).await?) };
    change(&app, id, what, subject, work).await
}

/// `DELETE /api/machines/{machine}/secrets`, unless a container needs it.
pub(crate) async fn remove_secret(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(Named { name }): Json<Named>,
) -> Result<StatusCode, ApiError> {
    let machine = app.machines.find(&id)?;
    unused(&machine, &name, refs::secrets)?;
    if known(&machine)?.secrets.iter().all(|s| s.name != name) {
        return Err(no("secret", &name));
    }
    let subject = name.clone();
    let work = async move { Ok(machine.remove_secret(&name).await?) };
    change(&app, id, "remove secret", subject, work).await
}

/// `POST /api/machines/{machine}/secrets/value`: what it is. Nobody keeps the
/// answer, and the log says that someone has asked.
pub(crate) async fn secret_value(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(Named { name }): Json<Named>,
) -> Result<impl IntoResponse, ApiError> {
    let machine = app.machines.find(&id)?;
    if known(&machine)?.secrets.iter().all(|s| s.name != name) {
        return Err(no("secret", &name));
    }
    let value = machine.secret_value(&name).await?;
    tracing::info!(machine = %id, %name, "showed a secret");
    let headers = [(header::CACHE_CONTROL, "no-store")];
    Ok((headers, axum::Json(SecretValue { value })))
}

/// `POST /api/machines/{machine}/registries`: logs in, or changes the login.
pub(crate) async fn log_in(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(login): Json<RegistryLogin>,
) -> Result<StatusCode, ApiError> {
    let RegistryLogin {
        registry,
        user,
        password,
    } = login;
    let Some(registry) = registry_name(&registry) else {
        let message = format!("\"{registry}\" isn't a registry: it's a name such as ghcr.io");
        return Err(ApiError::new(ErrorCode::BadRequest, message));
    };
    let is_line = |text: &str| !text.is_empty() && !text.contains(char::is_control);
    if !is_line(&user) || !is_line(&password) {
        let message = "a user name and a password are needed, each on one line";
        return Err(ApiError::new(ErrorCode::BadRequest, message));
    }
    let machine = app.machines.find(&id)?;
    let subject = registry.clone();
    let work = async move { Ok(machine.log_in(&registry, &user, &password).await?) };
    change(&app, id, "log in", subject, work).await
}

/// `DELETE /api/machines/{machine}/registries`.
pub(crate) async fn log_out(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(LogOut { registry }): Json<LogOut>,
) -> Result<StatusCode, ApiError> {
    let machine = app.machines.find(&id)?;
    let known = known(&machine)?;
    let login = known.logins.iter().find(|l| l.registry == registry);
    let login = login.cloned().ok_or_else(|| no("login for", &registry))?;
    let work = async move { Ok(machine.log_out(&login).await?) };
    change(&app, id, "log out", registry, work).await
}

/// `POST /api/machines/{machine}/variables`: a new one.
pub(crate) async fn add_variable(
    app: State<Arc<App>>,
    path: Path<String>,
    Json(new): Json<SetValue>,
) -> Result<StatusCode, ApiError> {
    if !refs::is_variable_name(&new.name) {
        let message = format!(
            "\"{}\" can't be used as a name: use letters, digits and '_', but no digit first",
            new.name
        );
        return Err(ApiError::new(ErrorCode::BadRequest, message));
    }
    let known = known(&*app.machines.find(&path)?)?;
    let there = known.variables.iter().find(|v| v.name == new.name);
    if let Some(file) = there.and_then(|v| v.file.as_ref()) {
        let message = format!("{} is set already, in {file}", new.name);
        return Err(ApiError::new(ErrorCode::Exists, message));
    }
    set_variable(app, path, new).await
}

/// `PUT /api/machines/{machine}/variables`: another value for one that sooth has
/// set.
pub(crate) async fn replace_variable(
    app: State<Arc<App>>,
    path: Path<String>,
    Json(new): Json<SetValue>,
) -> Result<StatusCode, ApiError> {
    ours(&*known(&*app.machines.find(&path)?)?, &new.name)?;
    set_variable(app, path, new).await
}

async fn set_variable(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    SetValue { name, value }: SetValue,
) -> Result<StatusCode, ApiError> {
    if value.is_empty() || value.contains(char::is_control) {
        let message = "a variable needs a value, on one line";
        return Err(ApiError::new(ErrorCode::BadRequest, message));
    }
    let machine = app.machines.find(&id)?;
    let subject = name.clone();
    let work = async move { Ok(machine.set_variable(&name, Some(&value)).await?) };
    change(&app, id, "set variable", subject, work).await
}

/// `DELETE /api/machines/{machine}/variables`, unless a quadlet uses it.
pub(crate) async fn remove_variable(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(Named { name }): Json<Named>,
) -> Result<StatusCode, ApiError> {
    let machine = app.machines.find(&id)?;
    unused(&machine, &name, refs::variables)?;
    ours(&*known(&machine)?, &name)?;
    let subject = name.clone();
    let work = async move { Ok(machine.set_variable(&name, None).await?) };
    change(&app, id, "remove variable", subject, work).await
}

/// What there is on the machine, if that is known.
fn known(machine: &Machine) -> Result<Arc<Supplies>, ApiError> {
    machine.transport()?;
    let known = machine.snapshot().supplies.clone();
    known.ok_or_else(|| {
        let message = "podman hasn't said yet what there is on this machine";
        ApiError::new(ErrorCode::Machine, message)
    })
}

fn ours(known: &Supplies, name: &str) -> Result<(), ApiError> {
    match known.variables.iter().find(|v| v.name == name) {
        Some(variable) if variable.is_ours() => Ok(()),
        Some(variable) => {
            let place = variable.file.as_deref().unwrap_or("another program");
            let message = format!("{name} isn't set by sooth, but by {place}");
            Err(ApiError::new(ErrorCode::BadRequest, message))
        }
        None => Err(no("variable", name)),
    }
}

/// An error that names the quadlets that use it, if there are any.
fn unused(
    machine: &Machine,
    name: &str,
    used: impl Fn(&Unit) -> BTreeSet<&str>,
) -> Result<(), ApiError> {
    let snapshot = machine.snapshot();
    let units = snapshot.units.values().map(|live| &*live.whole);
    let users = units.filter(|unit| used(unit).contains(name));
    let users: Vec<_> = users.map(|unit| unit.name.as_str()).collect();
    if users.is_empty() {
        return Ok(());
    }
    let message = format!("{name} is used by {}", users.join(", "));
    Err(ApiError::new(ErrorCode::InUse, message))
}

fn no(what: &str, name: &str) -> ApiError {
    ApiError::new(ErrorCode::NotFound, format!("there is no {what} {name}"))
}

/// Newer versions of podman allow more, and older ones only this.
fn is_secret_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.len() <= 253
        && name.chars().all(plain)
}

/// As podman wants it. People copy it from the browser, with what is around it.
fn registry_name(text: &str) -> Option<String> {
    let text = text.trim();
    let name = text.strip_prefix("https://").unwrap_or(text);
    let name = name.trim_end_matches('/');
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:/[]".contains(c);
    let begins = name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '[');
    let valid = begins && name.len() <= 255 && name.chars().all(plain) && !name.contains("://");
    valid.then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for good in ["a", "db-password", "0.x_Y"] {
            assert!(is_secret_name(good), "{good}");
        }
        for bad in ["", "-a", ".a", "a b", "a/b", "a,b", "ä", &"a".repeat(254)] {
            assert!(!is_secret_name(bad), "{bad}");
        }
        let registry = |text| registry_name(text).unwrap_or_default();
        assert_eq!(registry(" https://ghcr.io/ "), "ghcr.io");
        assert_eq!(registry("[::1]:5000/team"), "[::1]:5000/team");
        for bad in ["", "-x", "http://a", "a b", "$(id)"] {
            assert_eq!(registry(bad), "", "{bad}");
        }
    }
}
