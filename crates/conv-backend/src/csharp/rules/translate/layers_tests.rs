//! Row 2996: controller -> service behind an interface -> repository behind an
//! interface -> context. The project is `spikes/b2q/app-layers`, which
//! `spikes/b2q/run.sh` also answers against EF.

use crate::csharp::rules::tests::{convert_project, converted_folder, folder};

/// Every generated file, one text.
fn planted() -> String {
    converted_folder("spikes/b2q/app-layers")
        .files
        .values()
        .map(|f| f.render().text)
        .collect()
}

/// The functions of the list that are still a stub.
fn stubs<'a>(text: &str, functions: &[&'a str]) -> Vec<&'a str> {
    functions
        .iter()
        .copied()
        .filter(|f| text.contains(&format!("{f} not converted")))
        .collect()
}

#[test]
fn a_controller_calls_a_service_that_calls_a_repository() {
    let text = planted();
    let made = [
        "ProductRepository.FindAsync",
        "ProductRepository.InCategoryAsync",
        "ProductRepository.PageAsync",
        "ProductRepository.StockedAsync",
        "LayersController.Product",
        "LayersController.Full",
    ];
    assert_eq!(stubs(&text, &made), Vec::<&str>::new());
}

#[test]
fn a_service_reaches_a_repository_through_a_unit_of_work() {
    let text = planted();
    let made = [
        "CatalogService.Product",
        "CatalogService.InCategory",
        "CatalogService.Page",
        "CatalogService.Stocked",
    ];
    assert_eq!(stubs(&text, &made), Vec::<&str>::new());
}

#[test]
fn a_read_handed_back_without_await_is_the_read() {
    let text = planted();
    let made = ["ProductRepository.HasAsync", "CatalogService.Has"];
    assert_eq!(stubs(&text, &made), Vec::<&str>::new());
}

/// The planted project with one more line of set-up: the service is then not
/// the one class the registrations name.
fn also_registered(line: &str) -> String {
    let mut all = folder("spikes/b2q/app-layers");
    let program = all.iter_mut().find(|f| f.path == "Program.cs").unwrap();
    program.text = program.text.replace(
        "var app = builder.Build();",
        &format!("{line}\nvar app = builder.Build();"),
    );
    let (sources, manifests): (Vec<_>, Vec<_>) = all.iter().partition(|f| f.path.ends_with(".cs"));
    let manifests: Vec<(&str, &str)> = manifests
        .iter()
        .map(|f| (f.path.as_str(), f.text.as_str()))
        .collect();
    convert_project(
        &sources.into_iter().cloned().collect::<Vec<_>>(),
        &manifests,
    )
    .files
    .values()
    .map(|f| f.render().text)
    .collect()
}

#[test]
fn a_service_with_two_classes_a_factory_or_a_decorator_is_not_wired() {
    for line in [
        "builder.Services.AddScoped<ICatalogService, OtherService>();",
        "builder.Services.AddScoped<ICatalogService>(p => Make(p));",
        "builder.Services.Decorate<ICatalogService, CachedCatalog>();",
        "builder.Services.Scan(s => s.FromAssemblyOf<CatalogService>().AddClasses().AsImplementedInterfaces());",
    ] {
        let text = also_registered(line);
        assert!(
            text.contains("LayersController.Product not converted") || text.contains("BE-X003"),
            "{line}"
        );
        assert!(
            !text.contains("ICatalogService::Product(&*self.catalog"),
            "{line}"
        );
    }
}

#[test]
fn a_repository_returns_lists_graphs_projections_and_the_set_of_a_class() {
    let text = planted();
    let made = [
        "ProductRepository.FullAsync",
        "ProductRepository.LinesAsync",
        "CatalogService.Lines",
        "CatalogService.Full",
        "CatalogService.Stars",
        "CatalogService.StarCount",
        "ReviewRepository.AllAsync",
        "ReviewRepository.CountAsync",
    ];
    assert_eq!(stubs(&text, &made), Vec::<&str>::new());
}

#[test]
fn a_query_a_repository_gives_is_read_whole_with_what_the_caller_adds() {
    let text = planted();
    assert_eq!(stubs(&text, &["CatalogService.Cheap"]), Vec::<&str>::new());
}

#[test]
fn the_objects_of_the_judged_controller_can_all_be_made() {
    let text = planted();
    for class in [
        "ProductRepository",
        "ReviewRepository",
        "UnitOfWork",
        "CatalogService",
    ] {
        let made = format!("impl {class} {{\n    pub fn conv_make(scope:");
        assert!(text.contains(&made), "{class}");
    }
}
