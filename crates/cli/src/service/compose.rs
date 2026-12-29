//! The compose file of the service, rendered from `.env`.

use anyhow::{bail, Context, Result};
use soundmini_platform::paths::{create_private_dir, expand_user, write_private};
use std::path::{Path, PathBuf};

const COMPOSE_TEMPLATE: &str = include_str!("../../../../deploy/docker/compose.template.yml");

pub(crate) fn env_values(env_file: &Path) -> std::collections::HashMap<String, String> {
    soundmini_core::config::load_env(Some(env_file))
}

/// The folder of the compose file and the token; on Linux also of `.env`.
#[cfg(not(windows))]
pub(crate) fn compose_dir() -> Result<PathBuf> {
    let home = soundmini_platform::paths::home_dir().context("HOME is not set")?;
    Ok(home.join(".config/soundmini"))
}

#[cfg(windows)]
pub(crate) fn compose_dir() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    Ok(local.join("Soundmini"))
}

pub(crate) fn compose_path() -> Result<PathBuf> {
    Ok(compose_dir()?.join("docker-compose.yml"))
}

pub(crate) fn image() -> String {
    let image = std::env::var("SOUNDMINI_IMAGE")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| format!("ghcr.io/{}", crate::release::repo()));
    image.to_lowercase()
}

/// True when *addr* (an IP literal) can be bound on this host right now.
fn bind_address_available(addr: &str) -> bool {
    let Ok(ip) = addr.parse::<std::net::IpAddr>() else {
        return false;
    };
    // Port 0: the OS picks a free port; we only ask whether the address exists.
    std::net::TcpListener::bind(std::net::SocketAddr::new(ip, 0)).is_ok()
}

pub(crate) fn render_compose_with(
    env_file: &Path,
    map: &std::collections::HashMap<String, String>,
) -> Result<PathBuf> {
    render_compose_in(&compose_dir()?, env_file, map, docker_is_rootless())
}

/// Rootless Docker maps root in the container to the host user already.
fn docker_is_rootless() -> bool {
    cfg!(unix)
        && super::docker::docker(&["info", "--format", "{{.SecurityOptions}}"], true)
            .is_ok_and(|(ok, text)| ok && text.contains("name=rootless"))
}

/// The `user:` line: the container runs as the owner of the music, so that new
/// files do not belong to root. Different owners mean that only root in the
/// container can read the token and write everywhere: then there is no line.
#[cfg(unix)]
fn user_line(dirs: [&Path; 3]) -> String {
    use std::os::unix::fs::MetadataExt;
    let owner = |dir: &Path| dir.metadata().ok().map(|m| (m.uid(), m.gid()));
    match dirs.map(owner) {
        [Some((uid, gid)), Some((data, _)), Some((settings, _))]
            if uid == data && uid == settings =>
        {
            format!("    user: \"{uid}:{gid}\"")
        }
        _ => String::new(),
    }
}

fn render_compose_in(
    dir: &Path,
    env_file: &Path,
    map: &std::collections::HashMap<String, String>,
    rootless: bool,
) -> Result<PathBuf> {
    let merged: std::collections::HashMap<String, String> =
        soundmini_core::config::load_env(Some(env_file))
            .into_iter()
            .chain(map.iter().map(|(k, v)| (k.clone(), v.clone())))
            .collect();
    let get = |key: &str, default: &str| -> String {
        let value = merged
            .get(key)
            .map(|v| soundmini_core::config::normalize_value(v))
            .unwrap_or_default();
        if value.is_empty() {
            default.to_string()
        } else {
            value
        }
    };
    // ~ is expanded like Config does; Windows separators become forward slashes for compose.
    let expand = |raw: &str| -> String {
        let value = expand_user(raw).to_string_lossy().to_string();
        let slashed = value.replace('\\', "/");
        // A path written with doubled backslashes collapses to single slashes.
        if slashed.starts_with("//") {
            slashed
        } else {
            slashed.replace("//", "/")
        }
    };
    let music = expand(&get("MUSIC_DIR", ""));
    if music.is_empty() {
        bail!(
            "MUSIC_DIR is not set in {}. Set it with `soundmini init --set music-dir --value <absolute path>`.",
            env_file.display()
        );
    }
    let data = expand(&get("DATA_DIR", ""));
    let data = if data.is_empty() {
        format!("{}/.soundsave", music.trim_end_matches('/'))
    } else {
        data
    };
    // Publish the web port on the configured address; 0.0.0.0 already includes
    // loopback, and a second loopback entry on the same port makes compose fail
    // ("address already in use"). A specific interface (the VPN) plus loopback:
    // the host reaches the site on 127.0.0.1:PORT and Traefik over the VPN.
    let port = get("SOUNDSAVE_PORT", "8765");
    let bind = get("SOUNDSAVE_BIND_ADDR", "0.0.0.0");
    let mut ports = String::new();
    if bind == "0.0.0.0" || bind.is_empty() {
        // 0.0.0.0 publishes on every interface; keep it explicit (the port may be
        // reached from the VPN too).
        ports.push_str("    ports:\n      - \"0.0.0.0:");
        ports.push_str(&port);
        ports.push_str(":8765\"");
    } else {
        ports.push_str("    ports:\n      - \"127.0.0.1:");
        ports.push_str(&port);
        ports.push_str(":8765\"");
        if bind != "127.0.0.1" {
            // The VPN address changes between connections: publishing an address this
            // host does not hold makes `compose up` fail, which also drops the
            // loopback port. Add it only when it is bindable right now.
            if bind_address_available(&bind) {
                ports.push_str("\n      - \"");
                ports.push_str(&bind);
                ports.push(':');
                ports.push_str(&port);
                ports.push_str(":8765\"");
            } else {
                eprintln!(
                    "warning: {} is not an address of this host right now; publishing 127.0.0.1:{port} only",
                    bind
                );
            }
        }
    }
    // The token cannot travel in `.env` when stored as `dpapi:` — the Linux container
    // has no DPAPI key to reveal it. Decrypt it on the host and mount it as a Docker
    // secret instead: the plaintext never lands in this file or in `docker inspect`.
    create_private_dir(dir)?;
    #[cfg(unix)]
    let user = {
        // Docker creates a missing folder as root, and the container cannot write there.
        for path in [&music, &data] {
            std::fs::create_dir_all(path).with_context(|| format!("creating {path}"))?;
        }
        if rootless {
            String::new()
        } else {
            user_line([Path::new(&music), Path::new(&data), dir])
        }
    };
    #[cfg(not(unix))]
    let user = {
        let _ = rootless;
        String::new()
    };
    let token = soundmini_core::config::reveal(&get("YANDEX_TOKEN", ""))
        .or_else(|| soundmini_core::config::reveal(&get("API_KEY", "")));
    let token_path = dir.join("yandex_token");
    let secrets = if token.is_some() {
        // In place: a running container has this very file mounted.
        write_private(&token_path, token.as_deref().unwrap_or_default())
            .with_context(|| format!("writing {}", token_path.display()))?;
        "    secrets:\n      - yandex_token".to_string()
    } else {
        let _ = std::fs::remove_file(&token_path);
        String::new()
    };
    let secrets_top = if token.is_some() {
        let path = token_path.to_string_lossy().replace('\\', "/");
        format!("secrets:\n  yandex_token:\n    file: \"{path}\"")
    } else {
        String::new()
    };
    // The secrets stay in .env: compose reads it through env_file, not through this file.
    let env_path = env_file
        .canonicalize()
        .unwrap_or_else(|_| env_file.to_path_buf())
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    let text = COMPOSE_TEMPLATE
        .replace("{{IMAGE}}", &image())
        .replace("{{TAG}}", &get("SOUNDMINI_TAG", "latest"))
        .replace("{{PORTS}}", &ports)
        .replace("{{ENV_FILE}}", &env_path)
        .replace("{{MUSIC_DIR}}", &music)
        .replace("{{DATA_DIR}}", &data)
        .replace("{{MAIN_PLAYLIST}}", &get("MAIN_PLAYLIST", "Main"))
        .replace("{{MAX_DOWNLOADS}}", &get("MAX_DOWNLOADS", "20"))
        .replace("{{DELAY}}", &get("SOUNDSAVE_DELAY", "1.0"))
        .replace("{{USER}}", &user)
        .replace("{{SECRETS}}", &secrets)
        .replace("{{SECRETS_TOP}}", &secrets_top);
    let path = dir.join("docker-compose.yml");
    write_private(&path, &text)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bind_publishes_the_port_once() {
        // 0.0.0.0 already includes loopback; publishing 127.0.0.1 as well made
        // compose fail with "address already in use".
        let dir = std::env::temp_dir().join(format!("soundmini-port-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(
            &env,
            format!("MUSIC_DIR={}\nSOUNDSAVE_PORT=8966\n", dir.display()),
        )
        .unwrap();
        let map = soundmini_core::config::load_env(Some(&env));
        let rendered = render_compose_in(&dir, &env, &map, false).unwrap();
        let text = std::fs::read_to_string(&rendered).unwrap();
        assert!(text.contains("\"0.0.0.0:8966:8765\""), "{text}");
        assert!(
            !text.contains("127.0.0.1:8966"),
            "duplicate loopback port: {text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn token_is_mounted_as_a_secret_not_passed_as_env() {
        // A `dpapi:` value cannot be decrypted inside the Linux container; the host
        // decrypts it into a file and compose mounts that as a secret.
        let dir =
            std::env::temp_dir().join(format!("soundmini-secret-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(
            &env,
            format!("MUSIC_DIR={}\nYANDEX_TOKEN=plain-token-42\n", dir.display()),
        )
        .unwrap();
        let map = soundmini_core::config::load_env(Some(&env));
        let rendered = render_compose_in(&dir, &env, &map, false).unwrap();
        let text = std::fs::read_to_string(&rendered).unwrap();
        assert!(text.contains("secret"), "{text}");
        assert!(
            !text.contains("plain-token-42"),
            "token leaked into compose: {text}"
        );
        let token_file = rendered.parent().unwrap().join("yandex_token");
        assert_eq!(
            std::fs::read_to_string(&token_file).unwrap().trim(),
            "plain-token-42"
        );
        let _ = std::fs::remove_file(&token_file);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compose_paths_are_unquoted_and_slashed() {
        let dir =
            std::env::temp_dir().join(format!("soundmini-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        std::fs::write(
            &env,
            "MUSIC_DIR=\"E:\\\\!sound\"\nMAIN_PLAYLIST=Library\nSOUNDSAVE_PORT=8965\nSOUNDSAVE_BIND_ADDR=10.77.77.12\n",
        )
        .unwrap();
        let map = soundmini_core::config::load_env(Some(&env));
        let rendered = render_compose_in(&dir, &env, &map, false).unwrap();
        let text = std::fs::read_to_string(&rendered).unwrap();
        assert!(text.contains("\"E:/!sound:/music\""), "{text}");
        assert!(text.contains("MAIN_PLAYLIST: \"Library\""), "{text}");
        // The server inside the container must listen on all interfaces, or the
        // published port cannot reach it.
        assert!(text.contains("SOUNDSAVE_HOST: 0.0.0.0"), "{text}");
        // Loopback is always published, even when the VPN address is not on this host.
        assert!(text.contains("\"127.0.0.1:8965:8765\""), "{text}");
        if bind_address_available("10.77.77.12") {
            assert!(text.contains("\"10.77.77.12:8965:8765\""), "{text}");
        }
        assert!(text.contains("SOUNDSAVE_PORT: 8765"), "{text}");
        // The compose file must not hold secrets: they come from the env_file.
        // The empty values hide the ones of env_file from `docker inspect`.
        assert!(text.contains("YANDEX_TOKEN: \"\""), "{text}");
        assert!(text.contains("API_KEY: \"\""), "{text}");
        assert!(text.contains("env_file:"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_container_runs_as_the_owner_of_the_music() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = std::env::temp_dir().join(format!("soundmini-user-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let env = dir.join(".env");
        let music = dir.join("music");
        std::fs::write(
            &env,
            format!("MUSIC_DIR={}\nYANDEX_TOKEN=plain\n", music.display()),
        )
        .unwrap();
        let map = soundmini_core::config::load_env(Some(&env));
        let render = |rootless| {
            let file = render_compose_in(&dir, &env, &map, rootless).unwrap();
            std::fs::read_to_string(file).unwrap()
        };
        let text = render(false);
        // The folders exist before Docker can create them as root.
        let meta = music.join(".soundsave").metadata().unwrap();
        let user = format!("user: \"{}:{}\"", meta.uid(), meta.gid());
        assert!(text.contains(&user), "{text}");
        assert!(!render(true).contains("user:"));
        let mode = dir.join("yandex_token").metadata().unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
