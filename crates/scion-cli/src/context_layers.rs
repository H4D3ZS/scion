//! The layers of an app and of the framework, and what each may depend on.
//!
//! The app's names are the ones `skills/scion-rust-ddd` teaches. This is their one definition: the
//! `scion_layer` MCP tool and `scion check` both read it. Nothing here touches the file system.
//!
//! Two vocabularies are in use, for one scheme:
//!
//! | Here | Clean-architecture brief |
//! | --- | --- |
//! | `domain` | Domain |
//! | `ports` | Repository interfaces |
//! | `app` | Application |
//! | `state` | UI state and interaction |
//! | `contract` | not named: what the app and a server say to each other |
//! | `infra` | Infrastructure |
//! | `ui` | Presentation |
//! | `backend` | Backend |
//! | `shell` | not named: the composition root |
//!
//! `ports`, `state` and `contract` are for apps that want them apart. Without one of them its part is in
//! the layer around it: the ports in `app`, the state in `ui`, the contract in `infra`. A layer can also be
//! a module, see [`module_layer`].
//!
//! **`ui` never depends on `infra`.** The diagram in `skills/scion-rust-ddd` can be read either way.
//! This is the resolution: the shell wires infra in, so a screen can be tested without it.

/// Where a crate's `Cargo.toml` names its layer.
pub const LAYER_KEY: &str = "package.metadata.scion.layer";

/// Where it names those of its modules: `store = "state"`, `"store::disk" = "infra"`.
pub const MODULES_KEY: &str = "package.metadata.scion.modules";

/// A layer of an app. Dependencies point inward, to an earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// Entities, value objects and rules, in plain Rust.
    Domain,
    /// The traits the steps of the app need others to implement: repositories, gateways, clocks.
    Ports,
    /// Stores, queries, effects and, where they have no layer of their own, the ports they need.
    App,
    /// What a screen shows and what its controls do, with nothing of how it looks.
    State,
    /// What goes over the network, for both sides of it.
    Contract,
    /// Implementations of the ports: network, storage, vendor types.
    Infra,
    /// Screens, components and design tokens.
    Ui,
    /// Starts the app and wires the others together.
    Shell,
    /// The server. It shares the domain with the app, and no part of the app may depend on it.
    Backend,
}

impl Layer {
    /// Every layer, innermost first, and the server's last.
    pub const ALL: [Self; 9] = [
        Self::Domain,
        Self::Ports,
        Self::App,
        Self::State,
        Self::Contract,
        Self::Infra,
        Self::Ui,
        Self::Shell,
        Self::Backend,
    ];

    /// The name to use at [`LAYER_KEY`].
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Domain => "domain",
            Self::Ports => "ports",
            Self::App => "app",
            Self::State => "state",
            Self::Contract => "contract",
            Self::Infra => "infra",
            Self::Ui => "ui",
            Self::Shell => "shell",
            Self::Backend => "backend",
        }
    }

    /// The layer called `name`.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|layer| layer.name() == name)
    }

    /// The layers a crate of this one may depend on.
    #[must_use]
    pub const fn may_use(self) -> &'static [Self] {
        match self {
            Self::Domain => &[Self::Domain],
            Self::Ports => &[Self::Domain, Self::Ports],
            Self::App => &[Self::Domain, Self::Ports, Self::App],
            // Not `Ui`: what a screen shows can be tested without one.
            Self::State => &[Self::Domain, Self::Ports, Self::App, Self::State],
            // Not `Domain`: a server in another language has the contract and none of our types.
            Self::Contract => &[Self::Contract],
            Self::Infra => &[Self::Domain, Self::Ports, Self::App, Self::Contract, Self::Infra],
            // Not `Infra`: a screen knows the ports, and the shell says what is behind them.
            Self::Ui => &[Self::Domain, Self::Ports, Self::App, Self::State, Self::Ui],
            Self::Shell => &[
                Self::Domain,
                Self::Ports,
                Self::App,
                Self::State,
                Self::Contract,
                Self::Infra,
                Self::Ui,
                Self::Shell,
            ],
            Self::Backend => &[Self::Domain, Self::Ports, Self::App, Self::Contract, Self::Infra, Self::Backend],
        }
    }

    /// Whether a crate of this layer may depend on one of `other`.
    #[must_use]
    pub fn may_depend_on(self, other: Self) -> bool {
        self.may_use().contains(&other)
    }

    /// Whether a crate of this layer may use the framework.
    #[must_use]
    pub const fn may_use_framework(self) -> bool {
        !matches!(self, Self::Domain | Self::Ports | Self::Contract | Self::Backend)
    }

    /// What belongs here, in one line.
    #[must_use]
    pub const fn role(self) -> &'static str {
        match self {
            Self::Domain => "entities, value objects and rules in plain Rust; no framework, IO or DTOs",
            Self::Ports => "the traits infra implements, and why they fail; no step of the app, no IO",
            Self::App => "stores, queries, effects, and the port traits infra implements",
            Self::State => "what a screen shows and what its controls do; draws nothing",
            Self::Contract => "what goes over the network; no rule and no framework, for a server in any language",
            Self::Infra => "implements the ports; turns transport and vendor types into domain types",
            Self::Ui => "screens, components, tokens; sees ports, never infra",
            Self::Shell => "starts the app and wires infra to the ports",
            Self::Backend => "the server; builds without the app's screens and framework, and no part of the app may use it",
        }
    }
}

/// The layer of a crate: the one its manifest declares, or else the one its name or directory implies.
/// `dir` is relative to the project root. `Ok(None)` when nothing says.
///
/// # Errors
/// When `declared` names no layer.
pub fn layer_of(package: &str, dir: &str, declared: Option<&str>) -> Result<Option<Layer>, String> {
    if let Some(name) = declared {
        return Layer::parse(name).map(Some).ok_or_else(|| {
            let known = Layer::ALL.map(Layer::name).join(", ");
            format!("`{name}` is not a layer; the layers are {known}")
        });
    }
    let dir = dir.replace('\\', "/");
    let named = |prefix: &str| package.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
    Ok(if named("app-shell") {
        Some(Layer::Shell)
    } else if named("domain") {
        Some(Layer::Domain)
    } else if named("backend") {
        Some(Layer::Backend)
    } else if named("infra") {
        Some(Layer::Infra)
    } else if named("ui") || named("design-tokens") || dir.starts_with("crates/features/") {
        Some(Layer::Ui)
    } else if package.starts_with("app-") {
        Some(Layer::App)
    } else {
        None
    })
}

/// The layer of the module `name`, directly below the root of a crate of the layer `of`, when nothing
/// declares one: `state`, `screens` and `components` beside each other, and `ports` beside the steps that
/// need them. `None` when the name says nothing, which holds a module to its crate's layer alone.
#[must_use]
pub fn module_layer(of: Layer, name: &str) -> Option<Layer> {
    match (of, name) {
        (Layer::Ui, "state") => Some(Layer::State),
        (Layer::Ui, "screens" | "components") => Some(Layer::Ui),
        (Layer::App, "ports") => Some(Layer::Ports),
        // Beside its ports, an app crate has nothing but steps.
        (Layer::App, _) => Some(Layer::App),
        _ => None,
    }
}

/// A layer of the framework's own crates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FrameworkLayer {
    /// The arena, signals, clock and mutation ops.
    Core,
    /// Layout, routing, networking and device contracts, on the core alone.
    Service,
    /// What mounts native views and implements the contracts on one platform.
    Host,
    /// Components and themes, and `run_app`, which starts the host.
    Ui,
    /// The one crate apps depend on.
    Facade,
    /// Products built on the framework that live in `crates/`.
    Product,
    /// Developer tools. Never linked into an app.
    Tool,
    /// Apps, examples and labs.
    App,
}

impl FrameworkLayer {
    /// Its name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Service => "service",
            Self::Host => "host",
            Self::Ui => "ui",
            Self::Facade => "facade",
            Self::Product => "product",
            Self::Tool => "tool",
            Self::App => "app",
        }
    }

    /// The layers a crate of this one may depend on.
    #[must_use]
    pub const fn may_use(self) -> &'static [Self] {
        match self {
            Self::Core => &[],
            Self::Service => &[Self::Core, Self::Service],
            Self::Host => &[Self::Core, Self::Service],
            Self::Ui => &[Self::Core, Self::Service, Self::Host],
            Self::Facade => &[Self::Core, Self::Service, Self::Ui],
            Self::Product => &[Self::Core, Self::Service, Self::Facade, Self::Product],
            Self::Tool => &[Self::Core, Self::Service, Self::Host, Self::Ui, Self::Tool],
            Self::App => &[Self::Core, Self::Service, Self::Host, Self::Ui, Self::Facade, Self::Product, Self::App],
        }
    }

    /// What to know before editing a crate of this layer.
    #[must_use]
    pub const fn rule(self) -> &'static str {
        match self {
            Self::Core => "depends on no other crate here; no platform code, no unsafe",
            Self::Service => "platform-neutral: declares contracts that hosts implement",
            Self::Host => "platform calls and unsafe FFI live here; no host knows another, or scion-ui",
            Self::Ui => "safe Rust on scion-core nodes; hosts only to start the app, behind cfg(target_os)",
            Self::Facade => "re-exports only; apps depend on this",
            Self::Product => "no framework crate may depend on it",
            Self::Tool => "runs on the developer's machine; no app or framework crate may depend on it",
            Self::App => "safe Rust; nothing in crates/ may depend on it",
        }
    }
}

/// The layer of a crate of the framework's repository, or `None` for a crate in `crates/` that is not
/// listed here yet.
#[must_use]
pub fn framework_layer_of(package: &str, dir: &str) -> Option<FrameworkLayer> {
    if dir.starts_with("examples/") || dir.starts_with("apps/") {
        return Some(FrameworkLayer::App);
    }
    Some(match package {
        "scion-core" => FrameworkLayer::Core,
        "scion-layout" | "scion-router" | "scion-platform" | "scion-net" | "scion-ai" | "scion-plugin"
        | "scion-wasm-abi" | "scion-ota" | "scion-store-contract" | "scion-plugin-storekit2" | "scion-plugin-play-billing" | "scion-plugin-fcm"
        | "scion-plugin-material-expressive" => FrameworkLayer::Service,
        "scion-ios" | "scion-android" | "scion-web" => FrameworkLayer::Host,
        "scion-ui" => FrameworkLayer::Ui,
        "scion-framework" => FrameworkLayer::Facade,
        "scion-agent-protocol" | "scion-agent-cockpit" | "scion-plugin-store" | "scion-plugin-revenuecat" | "scion-plugin-stripe" => FrameworkLayer::Product,
        // The last two are a server's, and no app may link them.
        "scion-cli" | "scion-codesign" | "scion-ios-deploy" | "scion-push-server" | "scion-store-server" => FrameworkLayer::Tool,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependencies_point_inward() {
        for layer in Layer::ALL {
            assert_eq!(Layer::parse(layer.name()), Some(layer));
            assert!(layer.may_depend_on(layer));
            for used in layer.may_use() {
                assert!(*used <= layer, "{layer:?} -> {used:?}");
            }
        }
        assert!(!Layer::Domain.may_depend_on(Layer::App));
        assert!(!Layer::Ui.may_depend_on(Layer::Infra));
        assert!(!Layer::State.may_depend_on(Layer::Ui));
        assert!(!Layer::Ports.may_depend_on(Layer::App));
        assert!(!Layer::Contract.may_depend_on(Layer::Domain));
        assert!(Layer::Shell.may_depend_on(Layer::Infra));
        for layer in Layer::ALL {
            assert_eq!(layer.may_depend_on(Layer::Backend), layer == Layer::Backend);
        }
    }

    #[test]
    fn a_declared_layer_wins_over_the_name() {
        let implied = |package, dir| layer_of(package, dir, None).unwrap();
        assert_eq!(implied("domain", "crates/domain"), Some(Layer::Domain));
        assert_eq!(implied("domain-cart", "crates/domain-cart"), Some(Layer::Domain));
        assert_eq!(implied("app-ports", "crates/app-ports"), Some(Layer::App));
        assert_eq!(implied("infra-http", "crates/infra-http"), Some(Layer::Infra));
        assert_eq!(implied("backend", "crates/backend"), Some(Layer::Backend));
        assert_eq!(implied("ui-screens", "crates/ui-screens"), Some(Layer::Ui));
        // What `scion new` writes. The shell has the prefix of the layer below it.
        assert_eq!(implied("app-shell", "crates/app-shell"), Some(Layer::Shell));
        assert_eq!(implied("design-tokens", "crates/design-tokens"), Some(Layer::Ui));
        assert_eq!(implied("feature-home", "crates/features/home"), Some(Layer::Ui));
        // Newer than the crates that may have such a name, so these have to be declared.
        for unknown in ["my-app", "domainless", "uikit", "state", "ports", "api-contract"] {
            assert_eq!(implied(unknown, "crates/x"), None, "{unknown}");
        }
        assert_eq!(layer_of("domain-cart", "crates/domain-cart", Some("infra")), Ok(Some(Layer::Infra)));
        assert!(layer_of("x", "x", Some("core")).unwrap_err().contains("domain, ports, app, state, contract, infra, ui, shell, backend"));
    }
}
