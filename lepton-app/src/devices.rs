//! `/user/devices`: every device signed in as one of the viewer's service users, with search
//! and Sign out.
//!
//! These are devices that act as a service user, never as the person. The browsers and
//! passkeys someone signs in with are a different list, under Account Settings, Security
//! devices ([`crate::SecurityDevicesSection`]). Clicking a row opens the service user's page
//! at its Devices card.

use std::collections::HashMap;
use std::sync::Arc;

use leptos::prelude::*;
use leptos_router::hooks::use_navigate;
use leptos_router::{lazy_route, LazyRoute};
use orbital_data::{DataRecord, DataValue};
use orbital_datatable::{
    DataTable, DataTableColumnDef, DataTableEvents, DataTableRowModel, DataTableSource,
    DataTableToolbarConfig, PagingMode,
};
use uf_product::components::{
    Body1, Caption1, ContentContainer, EmptyState, SkeletonItemSize, Title3,
};
use uf_product::primitives::*;

use crate::paths;
use crate::service_users::devices::{DeviceAction, DeviceDialogs, DeviceView};

/// Every device signed in as one of the viewer's service users, most recently seen first.
#[uf_product_macros::server]
pub async fn list_my_devices() -> Result<Vec<DeviceView>, ServerFnError> {
    #[cfg(feature = "ssr")]
    {
        use crate::service_users::devices::ssr;

        let (v, _) = crate::service_users::server::ssr::session().await?;
        let mine = lepton_auth::service_users::list_my_service_users(&v)
            .await
            .map_err(|e| crate::service_users::server::ssr::service_user_err("devices", &e))?;
        let handles: HashMap<String, String> = mine
            .iter()
            .map(|s| (ssr::su_id(s), s.handle().clone()))
            .collect();
        let mut list = lepton_auth::device_signin::list_my_devices(&v)
            .await
            .map_err(|e| ssr::device_err("my_devices", &e))?;
        list.sort_by(|a, b| {
            let seen = |d: &lepton_auth::device_signin::DeviceListing| {
                d.last_seen_at.unwrap_or_else(|| *d.device.signed_in_at())
            };
            seen(b).cmp(&seen(a))
        });
        Ok(list.iter().map(|d| ssr::view(d, &handles)).collect())
    }
    #[cfg(not(feature = "ssr"))]
    {
        Err(ServerFnError::new("server only"))
    }
}

/// Does `device` match the search? Looks at the name, the app and the service user handle.
fn matches(device: &DeviceView, query: &str) -> bool {
    let q = query.trim().trim_start_matches('@').to_lowercase();
    q.is_empty()
        || device.name.to_lowercase().contains(&q)
        || device.client.to_lowercase().contains(&q)
        || device.handle.to_lowercase().contains(&q)
}

/// `/user/devices` page.
///
/// Wrap in [`uf_product::routes::RequireAuthenticated`] at the route.
#[component]
pub fn DevicesPage() -> impl IntoView {
    let devices = Resource::new(|| (), |()| list_my_devices());
    view! {
        <ContentContainer max_width="1100px".to_string() data_testid="signed-in-devices-page".to_string()>
            <Flex vertical=true gap=FlexGap::Large>
                <Flex vertical=true gap=FlexGap::Small>
                    <Title3>"Devices"</Title3>
                    <Caption1>"Devices and apps signed in as one of your service users. They never get your own access. The browsers and passkeys you sign in with are under Account Settings, Security devices."</Caption1>
                </Flex>
                <Transition fallback=|| view! { <DevicesLoading /> }>
                    {move || devices.get().map(|res| match res {
                        Ok(list) if list.is_empty() => view! {
                            <div data-testid="signed-in-devices-empty">
                                <Card>
                                    <EmptyState
                                        icon=icondata::AiAppstoreOutlined
                                        message="No devices yet"
                                        description="Run uf login --device on a computer, or sign in from a FamBam app, and pick one of your service users. It shows up here."
                                    />
                                </Card>
                            </div>
                        }.into_any(),
                        Ok(list) => view! {
                            <DevicesTable devices=list on_changed=Callback::new(move |()| devices.refetch()) />
                        }.into_any(),
                        Err(_) => view! {
                            <div data-testid="signed-in-devices-error">
                                <MessageBar intent=MessageBarIntent::Error>
                                    <MessageBarBody>"Couldn't load your devices. Try again."</MessageBarBody>
                                    <MessageBarActions>
                                        <div data-testid="signed-in-devices-retry">
                                            <Button on_click=Callback::new(move |_| devices.refetch())>"Try again"</Button>
                                        </div>
                                    </MessageBarActions>
                                </MessageBar>
                            </div>
                        }.into_any(),
                    })}
                </Transition>
            </Flex>
        </ContentContainer>
    }
}

#[component]
fn DevicesLoading() -> impl IntoView {
    view! {
        <div data-testid="signed-in-devices-loading">
            <Card>
                <CardContent>
                    <Skeleton>
                        {(0..4).map(|_| view! {
                            <Flex gap=FlexGap::Large>
                                <SkeletonItem size=Signal::from(SkeletonItemSize::S16) />
                                <SkeletonItem size=Signal::from(SkeletonItemSize::S16) />
                                <SkeletonItem size=Signal::from(SkeletonItemSize::S16) />
                            </Flex>
                        }).collect_view()}
                    </Skeleton>
                </CardContent>
            </Card>
        </div>
    }
}

fn record(d: &DeviceView) -> DataTableRowModel {
    let text = |v: String| DataValue::Text(v);
    DataTableRowModel::new(DataRecord::new(
        d.id.clone(),
        HashMap::from([
            ("device".to_string(), text(d.name.clone())),
            ("acts_as".to_string(), text(format!("@{}", d.handle))),
            (
                "last_seen".to_string(),
                text(d.last_seen.clone().unwrap_or_else(|| "Not yet".into())),
            ),
            (
                "until".to_string(),
                text(d.signed_in_until.clone().unwrap_or_default()),
            ),
            ("actions".to_string(), text(String::new())),
        ]),
    ))
}

#[component]
fn DevicesTable(devices: Vec<DeviceView>, on_changed: Callback<()>) -> impl IntoView {
    let navigate = use_navigate();
    let narrow = use_breakpoint_down(Breakpoint::Md);
    let all = StoredValue::new(devices);
    let query = RwSignal::new(String::new());
    let shown = Memo::new(move |_| {
        let q = query.get();
        all.with_value(|list| {
            list.iter()
                .filter(|d| matches(d, &q))
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let rows = RwSignal::new(Vec::new());
    Effect::new(move |_| rows.set(shown.get().iter().map(record).collect()));
    let action = RwSignal::new(None::<DeviceAction>);
    let find = move |id: &str| all.with_value(|list| list.iter().find(|d| d.id == id).cloned());

    let columns = move || {
        let device_view = Arc::new(move |r: DataRecord| {
            let Some(d) = find(&r.id) else {
                return ().into_any();
            };
            let test_id = format!("signed-in-devices-row-{}", d.name);
            view! {
                <div data-testid=test_id>
                    <Flex vertical=true>
                        <Body1>{d.name}</Body1>
                        <Caption1>{d.client}</Caption1>
                    </Flex>
                </div>
            }
            .into_any()
        });
        let actions_view = Arc::new(move |r: DataRecord| {
            let Some(d) = find(&r.id) else {
                return ().into_any();
            };
            let test_id = format!("signed-in-devices-sign-out-{}", d.name);
            view! {
                <div data-testid=test_id on:click=|ev| ev.stop_propagation()>
                    <Button
                        appearance=ButtonAppearance::Subtle
                        size=ButtonSize::Small
                        on_click=Callback::new(move |_| action.set(Some(DeviceAction::SignOut(d.clone()))))
                    >
                        "Sign out"
                    </Button>
                </div>
            }
            .into_any()
        });
        vec![
            DataTableColumnDef::new("device", "Device").with_cell_view(device_view),
            DataTableColumnDef::new("acts_as", "Acts as"),
            DataTableColumnDef::new("last_seen", "Last seen"),
            DataTableColumnDef::new("until", "Signed in until"),
            DataTableColumnDef::new("actions", "Actions").with_cell_view(actions_view),
        ]
    };
    let open_row = Callback::new(move |(id,): (String,)| {
        if let Some(d) = find(&id) {
            navigate(
                &format!("{}/{}#devices", paths::SERVICE_USERS, d.service_user_id),
                Default::default(),
            );
        }
    });

    view! {
        <Flex vertical=true gap=FlexGap::Medium>
            <div data-testid="signed-in-devices-search">
                <SearchBox
                    bind=SearchBoxBind::from(query)
                    appearance=SearchBoxAppearance::with_placeholder("Search devices")
                />
            </div>
            <Show
                when=move || !shown.with(Vec::is_empty)
                fallback=|| view! {
                    <div data-testid="signed-in-devices-no-match">
                        <Card>
                            <EmptyState
                                icon=icondata::AiSearchOutlined
                                message="No devices match that search"
                                description="Search looks at the device, the app and the service user."
                            />
                        </Card>
                    </div>
                }
            >
                <div data-testid="signed-in-devices-table">
                    {move || if narrow.get() {
                        // Below md the table's list view shows fields as text only, with no
                        // Sign out button, so phones get a card list instead.
                        view! {
                            <Card>
                                <CardContent>
                                    <Flex vertical=true gap=FlexGap::Medium>
                                        // Its own closure: component children are built untracked, so
                                        // the rows only follow the search when read in here.
                                        {move || shown.get().into_iter().map(|d| view! { <DeviceListRow device=d action=action /> }).collect_view()}
                                    </Flex>
                                </CardContent>
                            </Card>
                        }.into_any()
                    } else {
                        view! {
                            <DataTable
                                data_source=DataTableSource::Client(rows)
                                paging=PagingMode::None
                                toolbar_config=DataTableToolbarConfig {
                                    quick_search: false,
                                    filter_panel: false,
                                    column_picker: false,
                                    pivot: false,
                                    export_menu: false,
                                }
                                columns=columns()
                                auto_row_height=true
                                events=DataTableEvents {
                                    on_row_click: Some(open_row),
                                    ..Default::default()
                                }
                            />
                        }.into_any()
                    }}
                </div>
            </Show>
        </Flex>
        <DeviceDialogs action=action on_done=on_changed prefix="signed-in-devices" />
    }
}

/// One device on a phone: name (a link to its service user's page), app, who it acts as,
/// when it was last seen, and Sign out.
#[component]
fn DeviceListRow(device: DeviceView, action: RwSignal<Option<DeviceAction>>) -> impl IntoView {
    let href = format!(
        "{}/{}#devices",
        paths::SERVICE_USERS,
        device.service_user_id
    );
    let mut facts = vec![format!("@{}", device.handle)];
    facts.push(format!(
        "Last seen {}",
        device.last_seen.clone().unwrap_or_else(|| "not yet".into())
    ));
    if let Some(until) = &device.signed_in_until {
        facts.push(format!("Signed in until {until}"));
    }
    let row_id = format!("signed-in-devices-row-{}", device.name);
    let sign_out_id = format!("signed-in-devices-sign-out-{}", device.name);
    let name = device.name.clone();
    let client = device.client.clone();
    view! {
        <div data-testid=row_id>
            <Flex justify=FlexJustify::SpaceBetween align=FlexAlign::Center gap=FlexGap::Small wrap=FlexWrap::Wrap>
                <Flex vertical=true>
                    <Link href=href>{name}</Link>
                    <Caption1>{client}</Caption1>
                    <Caption1>{facts.join(" · ")}</Caption1>
                </Flex>
                <div data-testid=sign_out_id>
                    <Button
                        appearance=ButtonAppearance::Subtle
                        size=ButtonSize::Small
                        on_click=Callback::new(move |_| action.set(Some(DeviceAction::SignOut(device.clone()))))
                    >
                        "Sign out"
                    </Button>
                </div>
            </Flex>
        </div>
    }
}

/// Lazy `/user/devices` page.
#[derive(Clone, Copy, Debug, Default)]
pub struct DevicesRoute;

#[lazy_route]
impl LazyRoute for DevicesRoute {
    fn data() -> Self {
        Self
    }

    fn view(_this: Self) -> AnyView {
        view! {
            <uf_product::routes::RequireAuthenticated>
                <DevicesPage />
            </uf_product::routes::RequireAuthenticated>
        }
        .into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, client: &str, handle: &str) -> DeviceView {
        DeviceView {
            id: name.into(),
            name: name.into(),
            client: client.into(),
            service_user_id: "su".into(),
            handle: handle.into(),
            signed_in_on: "Nov 12, 2026".into(),
            last_seen: None,
            signed_in_until: None,
            asked_from: None,
        }
    }

    #[test]
    fn search_looks_at_name_app_and_handle() {
        let laptop = device("mei-laptop", "uf CLI 0.4 · Linux", "mei-laptop");
        let kitchen = device(
            "Kitchen dashboard",
            "FamBam dashboard 1.2",
            "home-dashboard",
        );
        assert!(matches(&laptop, "cli"));
        assert!(!matches(&kitchen, "cli"));
        assert!(matches(&kitchen, "@home"));
        assert!(matches(&kitchen, "KITCHEN"));
        assert!(matches(&kitchen, "  "));
    }
}
