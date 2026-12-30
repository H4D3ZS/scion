//! The iOS adapters of an app's plugins in the generated Xcode project: each is a static library target that
//! compiles the plugin's own files where they are, as a direct build does ([`super::adapters`]).

use std::collections::BTreeMap;

use super::adapters::Half;
use super::{Objects, Reference, list, quote};

/// The objects of an adapter that the rest of the project refers to.
pub(super) struct Rendered {
    pub(super) target: String,
    pub(super) dependency: String,
    pub(super) group: String,
    pub(super) product: String,
}

/// Adds the target of `half`, which uses the package products `packages`. It depends on them and does not link
/// them: a static library takes what it links into itself, and the app, which links them, would have them twice.
pub(super) fn render(objects: &mut Objects, half: &Half, packages: &[String]) -> Rendered {
    let module = half.module();
    let own = |what: &str| format!("adapter:{}:{what}", half.plugin);

    let (mut files, mut compiled) = (Vec::new(), Vec::new());
    let sources = half.files.swift.iter().chain(&half.files.clang);
    for source in sources {
        let kind = match source.extension().and_then(|extension| extension.to_str()) {
            Some("swift") => "sourcecode.swift",
            Some("m") => "sourcecode.c.objc",
            Some("mm") => "sourcecode.cpp.objcpp",
            Some("c") => "sourcecode.c.c",
            _ => "sourcecode.cpp.cpp",
        };
        let id = objects.file(&Reference::absolute(source, kind));
        compiled.push(objects.build(&own("sources"), &id, ""));
        files.push(id);
    }
    files.extend(half.files.headers.iter().map(|header| objects.file(&Reference::absolute(header, "sourcecode.c.h"))));
    let phases = [objects.phase(&own("sources"), "PBXSourcesBuildPhase", &compiled, "")];
    let needs: Vec<String> = packages
        .iter()
        .map(|id| objects.add(&own(&format!("package:{id}")), "PBXTargetDependency", &format!("productRef = {id};")))
        .collect();

    let product = objects.add(
        &own("product"),
        "PBXFileReference",
        &format!(
            "explicitFileType = archive.ar; includeInIndex = 0; path = {}; sourceTree = BUILT_PRODUCTS_DIR;",
            quote(&format!("lib{module}.a"))
        ),
    );
    let mut settings = BTreeMap::from([
        ("CLANG_CXX_LANGUAGE_STANDARD", "gnu++17".to_string()),
        ("CLANG_ENABLE_OBJC_ARC", "YES".to_string()),
        ("CODE_SIGNING_ALLOWED", "NO".to_string()),
        // One module for each plugin, so two of them may name their files and types alike.
        ("DEFINES_MODULE", "NO".to_string()),
        ("HEADER_SEARCH_PATHS", format!("$(inherited) \"{}\"", half.dir.display())),
        ("PRODUCT_MODULE_NAME", module.clone()),
        ("PRODUCT_NAME", module.clone()),
        // It is in the app, and nowhere else in the archive.
        ("SKIP_INSTALL", "YES".to_string()),
        ("SWIFT_OBJC_INTERFACE_HEADER_NAME", format!("{module}-Swift.h")),
        ("SWIFT_VERSION", "5.0".to_string()),
    ]);
    if let Some(header) = half.files.bridging_header() {
        settings.insert("SWIFT_OBJC_BRIDGING_HEADER", header.display().to_string());
    }
    let configurations = objects.configurations(&own("target"), &settings);
    let quoted = quote(&module);
    let packages = if packages.is_empty() { String::new() } else { format!(" packageProductDependencies = {};", list(packages)) };
    let target = objects.add(
        &own("target"),
        "PBXNativeTarget",
        &format!(
            "buildConfigurationList = {configurations}; buildPhases = {}; buildRules = (); dependencies = {}; name = {quoted};{packages} productName = {quoted}; productReference = {product}; productType = \"com.apple.product-type.library.static\";",
            list(&phases),
            list(&needs)
        ),
    );
    let dependency = objects.depend(&own(""), &target, &quoted);
    let group = objects.group(&format!("Plugin {}", half.plugin), &files);
    Rendered { target, dependency, group, product }
}
