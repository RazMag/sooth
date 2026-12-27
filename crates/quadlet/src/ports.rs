//! Which ports reach the host, what answers on them, and which collide.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::IpAddr;

use crate::image::image_name;
use crate::refs::{Reference, filled_in, references, users_of};
use crate::{EditError, FileName, Unit, UnitKind};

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

    pub fn overlaps(self, other: Self) -> bool {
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
    /// The only address of the host it can be reached at. `None` for all.
    pub address: Option<String>,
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

/// What the files don't say about ports.
#[derive(Debug, Clone, Copy)]
pub struct Known<'a> {
    /// The machine's variables, by name.
    pub variables: &'a BTreeMap<String, String>,
    /// The `EXPOSE` of the images from [`images_to_ask`] that are there.
    pub exposed: &'a BTreeMap<String, Vec<Port>>,
}

/// The ports of every unit in `all`. Lines podman wouldn't understand are left
/// out; its own check reports those. So are lines with a variable nobody knows
/// the value of.
pub fn mappings(all: &[Unit], variables: &BTreeMap<String, String>) -> Vec<Mapping> {
    let mut out = Vec::new();
    for unit in all {
        if on_host_network(unit, all) {
            out.extend(declared(unit).into_iter().map(|port| Mapping {
                unit: unit.name.clone(),
                address: None,
                host: Some(port.range),
                container: port,
                source: Source::HostNetwork,
            }));
        } else if publishes(unit) {
            let values = unit.get_all("PublishPort").into_iter();
            let values = values.filter_map(|value| filled_in(unit, value, variables));
            out.extend(values.filter_map(|value| published(unit, &value)));
        }
    }
    out
}

/// Whether podman heeds its `PublishPort=`. With the host's network it doesn't.
fn publishes(unit: &Unit) -> bool {
    use UnitKind::{Container, Kube, Pod};
    matches!(unit.kind(), Container | Pod | Kube) && !names_host_network(unit)
}

fn names_host_network(unit: &Unit) -> bool {
    unit.get_all("Network").contains(&"host")
}

/// `[[ip:][host port]:]container port[/protocol]`
fn published(unit: &Unit, value: &str) -> Option<Mapping> {
    let (value, protocol) = Protocol::split(value)?;
    let (rest, container) = match value.rsplit_once(':') {
        Some((rest, container)) => (Some(rest), container),
        None => (None, value),
    };
    let (address, host) = match rest.map(|r| r.rsplit_once(':').unwrap_or(("", r))) {
        None => ("", ""),
        Some((ip, port)) => match ip.strip_prefix('[') {
            Some(ip) => (ip.strip_suffix(']')?, port),
            None if ip.contains([':', ']']) => return None,
            None => (ip, port),
        },
    };
    let host = match host {
        "" => None,
        port => Some(PortRange::parse(port)?),
    };
    let everywhere = match address.parse::<IpAddr>() {
        Ok(ip) => ip.is_unspecified(),
        Err(_) => address.is_empty(),
    };
    Some(Mapping {
        unit: unit.name.clone(),
        address: (!everywhere).then(|| address.to_string()),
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
    names_host_network(container)
        || references(container).iter().any(|r| match r {
            Reference::Quadlet(name) if name.kind() == UnitKind::Pod => {
                all.iter().any(|u| u.name == *name && names_host_network(u))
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

/// The images whose `EXPOSE` can say which container in a pod answers.
pub fn images_to_ask(all: &[Unit], variables: &BTreeMap<String, String>) -> BTreeSet<String> {
    let pods = all.iter().filter(|u| u.kind() == UnitKind::Pod);
    let pods = pods.filter(|pod| publishes(pod) && !pod.get_all("PublishPort").is_empty());
    let members = pods.flat_map(|pod| users_of(pod, all));
    members
        .filter_map(|member| image_of(member, all, variables))
        .collect()
}

fn image_of(
    container: &Unit,
    all: &[Unit],
    variables: &BTreeMap<String, String>,
) -> Option<String> {
    let name = image_name(container, all)?;
    // In the quadlet that says so, but a variable means the same in all of them.
    filled_in(container, name, variables)
        .filter(|name| !name.contains('$'))
        .map(Into::into)
}

/// A port as a unit has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitPort {
    /// Of a pod if the unit is one of its members.
    pub mapping: Mapping,
    /// The members of the pod that answer. Empty if nobody knows, and for
    /// anything but a pod.
    pub answering: Vec<(FileName, Why)>,
    /// The other units that want the port too.
    pub clashes: Vec<FileName>,
}

/// Where each unit can be reached. A pod's port is listed for the pod, and also
/// for the members that answer on it. Units without any are left out.
pub fn by_unit(all: &[Unit], known: Known<'_>) -> BTreeMap<FileName, Vec<UnitPort>> {
    let mappings = mappings(all, known.variables);
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for mapping in &mappings {
        let mut answers = Vec::new();
        let pod = all
            .iter()
            .find(|u| u.name == mapping.unit && u.kind() == UnitKind::Pod);
        if let Some(pod) = pod {
            let members = users_of(pod, all).into_iter().map(|member| Member {
                unit: &member.name,
                declared: declared(member),
                image: image_of(member, all, known.variables)
                    .and_then(|image| known.exposed.get(&image).cloned())
                    .unwrap_or_default(),
            });
            let members: Vec<_> = members.collect();
            let found = answering(mapping, &members).into_iter();
            answers = found.map(|(name, why)| (name.clone(), why)).collect();
        }
        let port = UnitPort {
            mapping: mapping.clone(),
            answering: answers,
            clashes: clashes(mapping, &mappings).into_iter().cloned().collect(),
        };
        for (member, _) in &port.answering {
            out.entry(member.clone()).or_default().push(port.clone());
        }
        out.entry(mapping.unit.clone()).or_default().push(port);
    }
    out
}

/// The other units that want the same port on the host, except on another
/// address. An address nobody can read may be any.
pub fn clashes<'a>(mapping: &Mapping, all: &'a [Mapping]) -> Vec<&'a FileName> {
    let Some(host) = mapping.host else {
        return Vec::new();
    };
    let mut out: Vec<&FileName> = all
        .iter()
        .filter(|o| o.unit != mapping.unit)
        .filter(|o| o.container.protocol == mapping.container.protocol)
        .filter(|o| o.host.is_some_and(|h| h.overlaps(host)))
        .filter(|o| !apart(mapping, o))
        .map(|o| &o.unit)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Whether they are for two addresses that can't be the same.
fn apart(a: &Mapping, b: &Mapping) -> bool {
    let ip = |m: &Mapping| m.address.as_ref()?.parse::<IpAddr>().ok();
    ip(a).zip(ip(b)).is_some_and(|(a, b)| a != b)
}

/// Takes the port out of a container's `ExposeHostPort=`, or puts it in. False
/// if there is nothing to do.
pub fn declare(container: &mut Unit, port: Port, answers: bool) -> Result<bool, EditError> {
    let section = container.kind().section();
    let having = |value: &&str| Port::parse(value).is_some_and(|p| p.overlaps(port));
    let values = container.get_all("ExposeHostPort");
    let values: Vec<String> = values.into_iter().filter(having).map(Into::into).collect();
    if answers == !values.is_empty() {
        return Ok(false);
    }
    if answers {
        let text = port.to_string();
        let text = text.strip_suffix("/tcp").unwrap_or(&text);
        container.file.add(section, "ExposeHostPort", text)?;
    }
    for value in values {
        let file = &mut container.file;
        file.remove_value(section, "ExposeHostPort", &value)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::testing::unit;

    fn publish(file: &str, value: &str) -> Option<Mapping> {
        let section = FileName::parse(file).unwrap().kind().section();
        let unit = unit(file, &format!("[{section}]\nPublishPort={value}\n"));
        mappings(&[unit], &BTreeMap::new()).pop()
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
            // Podman throws these ports away.
            unit("h.pod", "[Pod]\nNetwork=host\nPublishPort=1:1\n"),
            unit(
                "m.container",
                "[Container]\nPod=h.pod\nExposeHostPort=9000\n",
            ),
        ];
        let found = mappings(&all, &BTreeMap::new());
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
            unit("db.container", "[Container]\nPod=p.pod\nImage=x/app:1\n"),
            unit(
                "alone.container",
                "[Container]\nExposeHostPort=80\nPublishPort=9000:80\n",
            ),
        ];
        let none = BTreeMap::new();
        let asked = images_to_ask(&all, &none);
        assert_eq!(asked, BTreeSet::from(["x/app:1".to_string()]));
        let exposed = BTreeMap::from([("x/app:1".to_string(), vec![port("443")])]);
        let known = |exposed| Known {
            variables: &none,
            exposed,
        };
        let of = |i: usize, exposed| -> Vec<String> {
            let found = by_unit(&all, known(exposed));
            let ports = found.get(&all[i].name).into_iter().flatten();
            ports.map(|p| p.mapping.host.unwrap().to_string()).collect()
        };
        let empty = BTreeMap::new();
        assert_eq!(of(0, &empty), ["8080", "8443"]);
        assert_eq!(of(1, &empty), ["8080"]);
        assert!(of(2, &empty).is_empty());
        assert_eq!(of(3, &empty), ["9000"]);
        assert_eq!(of(2, &exposed), ["8443"]);
        let ports = &by_unit(&all, known(&exposed))[&all[0].name];
        let app = &all[1].name;
        assert_eq!(ports[0].answering, [(app.clone(), Why::Declared)]);
        assert_eq!(ports[1].answering, [(all[2].name.clone(), Why::Image)]);
    }

    #[test]
    fn variables_and_addresses_count() {
        let all = [
            unit("a.container", "[Container]\nPublishPort=${IP}:${PORT}:80\n"),
            unit("b.container", "[Container]\nPublishPort=8080:80\n"),
            unit(
                "c.container",
                "[Container]\nPublishPort=127.0.0.2:8080:80\n",
            ),
            unit("d.container", "[Container]\nPublishPort=${NO}:80\n"),
            unit(
                "e.container",
                "[Container]\nPublishPort=${PORT}:80\n[Service]\nEnvironment=PORT=1\n",
            ),
        ];
        let set = [("IP", "127.0.0.1"), ("PORT", "8080")];
        let variables = set.map(|(name, value)| (name.to_string(), value.to_string()));
        let found = mappings(&all, &BTreeMap::from(variables));
        let who: Vec<_> = found.iter().map(|m| m.unit.stem()).collect();
        assert_eq!(who, ["a", "b", "c"]);
        assert_eq!(found[0].address.as_deref(), Some("127.0.0.1"));
        let clash = |i: usize| clashes(&found[i], &found).len();
        // The one that is open everywhere is in the way of both others.
        assert_eq!([clash(0), clash(1), clash(2)], [1, 2, 1]);
        for (value, address) in [
            ("0.0.0.0:1:1", None),
            ("[::]:1:1", None),
            ("[::1]:1:1", Some("::1")),
        ] {
            let found = publish("a.container", value).unwrap();
            assert_eq!(found.address.as_deref(), address);
        }
    }

    #[test]
    fn who_answers_can_be_written_down() {
        let mut app = unit("app.container", "[Container]\nImage=x\n");
        let mut declare = |port: &str, answers| {
            let done = declare(&mut app, Port::parse(port).unwrap(), answers).unwrap();
            (done, app.file.to_string())
        };
        let with = |lines: &str| format!("[Container]\nImage=x\n{lines}");
        let one = with("ExposeHostPort=80\n");
        assert_eq!(declare("80", true), (true, one.clone()));
        assert_eq!(declare("80/tcp", true), (false, one));
        let two = with("ExposeHostPort=80\nExposeHostPort=50-59/udp\n");
        assert_eq!(declare("50-59/udp", true), (true, two.clone()));
        assert_eq!(declare("80/udp", false), (false, two));
        let left = with("ExposeHostPort=80\n");
        assert_eq!(declare("55/udp", false), (true, left));
    }

    #[test]
    fn ports_read_back_as_written() {
        assert_eq!(port("80").to_string(), "80/tcp");
        assert_eq!(port("8000-8010/udp").to_string(), "8000-8010/udp");
        assert_eq!(Port::parse("http"), None);
    }
}
