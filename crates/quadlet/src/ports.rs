//! Which ports reach the host, what answers on them, and which collide.

use std::collections::BTreeMap;
use std::fmt;

use crate::refs::{Reference, references, users_of};
use crate::{FileName, Unit, UnitKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Protocol {
    Tcp,
    Udp,
    Sctp,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
            Self::Sctp => "sctp",
        }
    }

    /// Splits off `/udp` and the like. No suffix means TCP.
    fn split(value: &str) -> Option<(&str, Self)> {
        match value.rsplit_once('/') {
            None => Some((value, Self::Tcp)),
            Some((rest, name)) => [Self::Tcp, Self::Udp, Self::Sctp]
                .into_iter()
                .find(|p| p.as_str() == name)
                .map(|p| (rest, p)),
        }
    }
}

/// One port, or several in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PortRange {
    pub start: u16,
    /// The same as `start` for a single port.
    pub end: u16,
}

impl PortRange {
    fn parse(s: &str) -> Option<Self> {
        let (start, end) = s.split_once('-').unwrap_or((s, s));
        let (start, end) = (start.parse().ok()?, end.parse().ok()?);
        (start <= end).then_some(Self { start, end })
    }

    fn overlaps(self, other: Self) -> bool {
        self.start <= other.end && other.start <= self.end
    }
}

impl fmt::Display for PortRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.start == self.end {
            write!(f, "{}", self.start)
        } else {
            write!(f, "{}-{}", self.start, self.end)
        }
    }
}

/// A port inside a container, as in `ExposeHostPort=80/tcp` or an image's
/// `EXPOSE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Port {
    pub range: PortRange,
    pub protocol: Protocol,
}

impl Port {
    pub fn parse(s: &str) -> Option<Self> {
        let (range, protocol) = Protocol::split(s)?;
        Some(Self {
            range: PortRange::parse(range)?,
            protocol,
        })
    }

    fn overlaps(self, other: Self) -> bool {
        self.protocol == other.protocol && self.range.overlaps(other.range)
    }
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.range, self.protocol.as_str())
    }
}

/// A port of a unit that can be reached from outside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    pub unit: FileName,
    /// The port on the host. `None` when podman picks one at each start.
    pub host: Option<PortRange>,
    pub container: Port,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `PublishPort=`
    Published,
    /// `ExposeHostPort=` of a container that shares the host's network, where
    /// the port in the container is the port on the host.
    HostNetwork,
}

/// The ports of every unit in `all`. Lines podman wouldn't understand are left
/// out; its own check reports those.
pub fn mappings(all: &[Unit]) -> Vec<Mapping> {
    let mut out = Vec::new();
    for unit in all {
        if matches!(
            unit.kind(),
            UnitKind::Container | UnitKind::Pod | UnitKind::Kube
        ) {
            let values = unit.get_all("PublishPort");
            out.extend(values.into_iter().filter_map(|v| published(unit, v)));
        }
        if on_host_network(unit, all) {
            out.extend(declared(unit).into_iter().map(|port| Mapping {
                unit: unit.name.clone(),
                host: Some(port.range),
                container: port,
                source: Source::HostNetwork,
            }));
        }
    }
    out
}

/// `[[ip:][host port]:]container port[/protocol]`
fn published(unit: &Unit, value: &str) -> Option<Mapping> {
    let (value, protocol) = Protocol::split(value)?;
    let (rest, container) = match value.rsplit_once(':') {
        Some((rest, container)) => (Some(rest), container),
        None => (None, value),
    };
    let host = rest.map(|r| match r.rsplit_once(':') {
        Some((ip, port)) if ip.starts_with('[') == ip.ends_with(']') => {
            (ip.starts_with('[') || !ip.contains(':')).then_some(port)
        }
        Some(_) => None,
        None => Some(r),
    });
    let host = match host {
        Some(None) => return None,
        None | Some(Some("")) => None,
        Some(Some(port)) => Some(PortRange::parse(port)?),
    };
    Some(Mapping {
        unit: unit.name.clone(),
        host,
        container: Port {
            range: PortRange::parse(container)?,
            protocol,
        },
        source: Source::Published,
    })
}

/// The ports a container says it listens on, in `ExposeHostPort=`. Podman does
/// nothing with it, which makes it the place to record which container in a
/// pod answers on a port.
pub fn declared(container: &Unit) -> Vec<Port> {
    if container.kind() != UnitKind::Container {
        return Vec::new();
    }
    let values = container.get_all("ExposeHostPort");
    values.into_iter().filter_map(Port::parse).collect()
}

/// Whether a container shares the host's network, by itself or through its pod.
pub fn on_host_network(container: &Unit, all: &[Unit]) -> bool {
    if container.kind() != UnitKind::Container {
        return false;
    }
    let host = |u: &Unit| u.get_all("Network").contains(&"host");
    host(container)
        || references(container).iter().any(|r| match r {
            Reference::Quadlet(name) if name.kind() == UnitKind::Pod => {
                all.iter().any(|u| u.name == *name && host(u))
            }
            _ => false,
        })
}

/// The ports a pod's member listens on.
#[derive(Debug, Clone)]
pub struct Member<'a> {
    pub unit: &'a FileName,
    /// From its quadlet: [`declared`].
    pub declared: Vec<Port>,
    /// From its image's `EXPOSE`. Empty if the image isn't there to ask.
    pub image: Vec<Port>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Declared,
    Image,
}

/// The members that answer on a pod's port. A quadlet that claims the port
/// beats any number of images that mention it. Empty if none does either.
pub fn answering<'a>(mapping: &Mapping, members: &[Member<'a>]) -> Vec<(&'a FileName, Why)> {
    let having = |ports: for<'m> fn(&'m Member<'a>) -> &'m [Port], why| -> Vec<_> {
        members
            .iter()
            .filter(|m| ports(m).iter().any(|p| p.overlaps(mapping.container)))
            .map(|m| (m.unit, why))
            .collect()
    };
    let declared = having(|m| &m.declared, Why::Declared);
    if declared.is_empty() {
        having(|m| &m.image, Why::Image)
    } else {
        declared
    }
}

/// Where each unit can be reached. A pod's port is listed for the pod, and also
/// for the members that claim it. Units without any are left out.
pub fn by_unit(all: &[Unit]) -> BTreeMap<&FileName, Vec<Mapping>> {
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for mapping in mappings(all) {
        let Some(unit) = all.iter().find(|u| u.name == mapping.unit) else {
            continue;
        };
        if unit.kind() == UnitKind::Pod {
            let members = users_of(unit, all).into_iter().map(|member| Member {
                unit: &member.name,
                declared: declared(member),
                image: Vec::new(),
            });
            let members: Vec<_> = members.collect();
            for (member, _) in answering(&mapping, &members) {
                out.entry(member).or_default().push(mapping.clone());
            }
        }
        out.entry(&unit.name).or_default().push(mapping);
    }
    out
}

/// The other units that want the same port on the host. The address in
/// `PublishPort=` is ignored: a false alarm is better than a missed clash.
pub fn clashes<'a>(mapping: &Mapping, all: &'a [Mapping]) -> Vec<&'a FileName> {
    let Some(host) = mapping.host else {
        return Vec::new();
    };
    let mut out: Vec<&FileName> = all
        .iter()
        .filter(|o| o.unit != mapping.unit)
        .filter(|o| o.container.protocol == mapping.container.protocol)
        .filter(|o| o.host.is_some_and(|h| h.overlaps(host)))
        .map(|o| &o.unit)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::testing::unit;

    fn publish(file: &str, value: &str) -> Option<Mapping> {
        let section = FileName::parse(file).unwrap().kind().section();
        let unit = unit(file, &format!("[{section}]\nPublishPort={value}\n"));
        mappings(&[unit]).pop()
    }

    fn port(s: &str) -> Port {
        Port::parse(s).unwrap()
    }

    #[test]
    fn reads_every_form_of_publish_port() {
        for (value, host, container) in [
            ("80", None, "80/tcp"),
            ("8080:80", Some("8080"), "80/tcp"),
            ("127.0.0.1:8080:80", Some("8080"), "80/tcp"),
            ("127.0.0.1::80", None, "80/tcp"),
            ("[::1]:8080:80", Some("8080"), "80/tcp"),
            ("[::1]::80", None, "80/tcp"),
            ("53:53/udp", Some("53"), "53/udp"),
            ("80:80/sctp", Some("80"), "80/sctp"),
            ("8000-8010:8000-8010", Some("8000-8010"), "8000-8010/tcp"),
        ] {
            let m = publish("a.container", value).unwrap();
            assert_eq!(m.host.map(|h| h.to_string()).as_deref(), host, "{value}");
            assert_eq!(m.container.to_string(), container, "{value}");
        }
        for bad in [
            "",
            "not-a-port",
            "8080:80/icmp",
            "1:2:3:4:5",
            "9-1:80",
            "${P}:80",
            "[::1:8080:80",
        ] {
            assert_eq!(publish("a.container", bad), None, "{bad}");
        }
        assert!(publish("k.kube", "8080:80").is_some());
        assert!(publish("p.pod", "8080:80").is_some());
    }

    #[test]
    fn clashes_need_the_same_port_and_protocol_in_another_unit() {
        let all: Vec<Mapping> = [
            ("a.container", "8080:80"),
            ("a.container", "9000:90"),
            ("a.container", "8080:81"),
            ("b.container", "8080-8090:8081"),
            ("c.container", "8080:80/udp"),
            ("d.pod", "8085:80"),
            ("e.container", "80"),
            ("f.container", "80"),
        ]
        .iter()
        .map(|(file, value)| publish(file, value).unwrap())
        .collect();
        let clash =
            |i: usize| -> Vec<&str> { clashes(&all[i], &all).iter().map(|f| f.as_str()).collect() };
        assert_eq!(clash(0), ["b.container"]);
        assert!(clash(1).is_empty());
        assert_eq!(clash(3), ["a.container", "d.pod"]);
        assert!(clash(4).is_empty());
        assert!(clash(6).is_empty());
    }

    #[test]
    fn host_network_ports_come_from_expose_host_port() {
        let all = [
            unit(
                "a.container",
                "[Container]\nNetwork=host\nExposeHostPort=8080\nExposeHostPort=5000-5002/udp\nExposeHostPort=bad\n",
            ),
            unit(
                "b.container",
                "[Container]\nPublishPort=8080:80\nExposeHostPort=80\n",
            ),
            unit("h.pod", "[Pod]\nNetwork=host\n"),
            unit(
                "m.container",
                "[Container]\nPod=h.pod\nExposeHostPort=9000\n",
            ),
        ];
        let found = mappings(&all);
        let list: Vec<_> = found
            .iter()
            .map(|m| (m.unit.as_str(), m.container.to_string(), m.source))
            .collect();
        assert_eq!(
            list,
            [
                ("a.container", "8080/tcp".into(), Source::HostNetwork),
                ("a.container", "5000-5002/udp".into(), Source::HostNetwork),
                ("b.container", "80/tcp".into(), Source::Published),
                ("m.container", "9000/tcp".into(), Source::HostNetwork),
            ]
        );
        assert_eq!(clashes(&found[0], &found)[0].as_str(), "b.container");
    }

    #[test]
    fn the_quadlet_decides_which_member_answers() {
        let names = ["app", "proxy", "dns"].map(|n| FileName::new(n, UnitKind::Container).unwrap());
        let members = [
            Member {
                unit: &names[0],
                declared: vec![],
                image: vec![port("80"), port("443")],
            },
            Member {
                unit: &names[1],
                declared: vec![port("80")],
                image: vec![],
            },
            Member {
                unit: &names[2],
                declared: vec![port("53/udp")],
                image: vec![port("443")],
            },
        ];
        let who = |value: &str| -> Vec<(&str, Why)> {
            answering(&publish("p.pod", value).unwrap(), &members)
                .into_iter()
                .map(|(f, why)| (f.stem(), why))
                .collect()
        };
        assert_eq!(who("8080:80"), [("proxy", Why::Declared)]);
        assert_eq!(who("8443:443"), [("app", Why::Image), ("dns", Why::Image)]);
        assert_eq!(who("53:53/udp"), [("dns", Why::Declared)]);
        assert!(who("53:53").is_empty());
        assert!(who("9000:9000").is_empty());
    }

    #[test]
    fn a_pods_ports_are_also_its_members() {
        let all = [
            unit(
                "p.pod",
                "[Pod]\nPublishPort=8080:80\nPublishPort=8443:443\n",
            ),
            unit(
                "app.container",
                "[Container]\nPod=p.pod\nExposeHostPort=80\n",
            ),
            unit("db.container", "[Container]\nPod=p.pod\n"),
            unit(
                "alone.container",
                "[Container]\nExposeHostPort=80\nPublishPort=9000:80\n",
            ),
        ];
        let found = by_unit(&all);
        let of = |i: usize| -> Vec<String> {
            let ports = found.get(&all[i].name).into_iter().flatten();
            ports.map(|m| m.host.unwrap().to_string()).collect()
        };
        assert_eq!(of(0), ["8080", "8443"]);
        assert_eq!(of(1), ["8080"]);
        assert!(of(2).is_empty());
        assert_eq!(of(3), ["9000"]);
    }

    #[test]
    fn ports_read_back_as_written() {
        assert_eq!(port("80").to_string(), "80/tcp");
        assert_eq!(port("8000-8010/udp").to_string(), "8000-8010/udp");
        assert_eq!(Port::parse("http"), None);
    }
}
