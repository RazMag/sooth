//! What only podman knows.

use std::collections::BTreeMap;
use std::time::Duration;

use quadlet::ports::Port;

use crate::{Cmd, Error, Output, Result, Transport};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Starting,
    Healthy,
    Unhealthy,
}

impl Transport {
    /// The ports each of these images says it listens on (`EXPOSE`). An image
    /// that isn't on the machine is left out.
    pub async fn exposed_ports(&self, images: &[&str]) -> Result<BTreeMap<String, Vec<Port>>> {
        let script = r#"
for i; do
  ports=$(podman image inspect --format \
    '{{range $k, $v := .Config.ExposedPorts}}{{$k}} {{end}}' -- "$i" 2>/dev/null) &&
    printf '%s\t%s\n' "$i" "$ports"
done
exit 0
"#;
        let mut cmd = Cmd::script("podman image inspect", script).timeout(Duration::from_secs(60));
        for image in images {
            cmd = cmd.arg(*image);
        }
        Ok(self
            .run(cmd)
            .await?
            .text()
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(image, ports)| {
                let ports = ports.split_whitespace().filter_map(Port::parse);
                (image.to_string(), ports.collect())
            })
            .collect())
    }

    /// The health of the running containers that have a health check, by
    /// container name.
    pub async fn health(&self) -> Result<BTreeMap<String, Health>> {
        let cmd = Cmd::program(&["podman", "ps", "--format", "{{.Names}}\t{{.Status}}"]);
        Ok(read_health(&self.run(cmd).await?.text()))
    }

    /// Those of the images that aren't on the machine.
    pub async fn missing_images(&self, images: &[String]) -> Result<Vec<String>> {
        let script = r#"
command -v podman >/dev/null || { echo "podman is missing on this machine" >&2; exit 1; }
for i; do
  podman image exists -- "$i"
  case $? in 0) ;; 1) printf '%s\n' "$i" ;; *) exit 1 ;; esac
done
"#;
        let cmd = Cmd::script("podman image exists", script).timeout(Duration::from_secs(60));
        let cmd = images.iter().fold(cmd, |cmd, image| cmd.arg(image));
        let out = self.run(cmd).await?.text();
        Ok(out.lines().map(str::to_string).collect())
    }

    /// The id of an image that is on the machine. `None` if there is none of that name.
    pub async fn image_id(&self, image: &str) -> Result<Option<String>> {
        let cmd = Cmd::program(&[
            "podman",
            "image",
            "inspect",
            "--format={{.Id}}",
            "--",
            image,
        ]);
        let out = self.output(cmd).await?;
        Ok((out.code == 0).then(|| out.text().trim().to_string()))
    }

    /// Downloads an image, or what of it is new, and gives its id. The error is podman's own.
    pub async fn pull(&self, image: &str) -> Result<String> {
        let cmd = Cmd::program(&["podman", "pull", "--quiet", "--", image]);
        let result = self.run(cmd.timeout(Duration::from_secs(30 * 60))).await;
        let id = |out: Output| {
            let text = out.text();
            let last = text.lines().next_back().unwrap_or_default();
            last.trim().to_string()
        };
        result.map(id).map_err(|e| match e {
            // Everything before the last line is progress.
            Error::Failed {
                what,
                code,
                message,
            } => Error::Failed {
                what,
                code,
                message: message
                    .lines()
                    .next_back()
                    .unwrap_or_default()
                    .trim_start_matches("Error: ")
                    .to_string(),
            },
            e => e,
        })
    }
}

/// `web    Up 3 hours (healthy)`
fn read_health(output: &str) -> BTreeMap<String, Health> {
    output
        .lines()
        .filter_map(|line| {
            let (name, status) = line.split_once('\t')?;
            let (_, health) = status.trim_end().strip_suffix(')')?.rsplit_once('(')?;
            let health = match health {
                "starting" => Health::Starting,
                "healthy" => Health::Healthy,
                "unhealthy" => Health::Unhealthy,
                _ => return None,
            };
            Some((name.to_string(), health))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_from_the_status() {
        let text = "a\tUp 3 hours (healthy)\nb\tUp 2 seconds (starting)\nc\tUp 3 hours\nd\tExited (0) 1 hour ago\ne\tUp 1 hour (unhealthy)\nf\tUp 1 hour (Paused)\n";
        assert_eq!(
            read_health(text),
            BTreeMap::from([
                ("a".to_string(), Health::Healthy),
                ("b".to_string(), Health::Starting),
                ("e".to_string(), Health::Unhealthy),
            ])
        );
    }
}
