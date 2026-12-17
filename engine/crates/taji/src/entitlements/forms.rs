//! The link forms the sheet draws (`GET /read/link/forms`): each enabled
//! plugin manifest's `[[link]]`, their plugins in the order a device's link
//! lists them (`Ties.listed`), unnamed ones after in declared order. A form's words, fields and sources are its declaration's;
//! the verb and fixed arguments it posts, its sealed re-link and the vault
//! record its verdict is read at are the kernel's (`seat`), read off its
//! channel's, voice or remote-access arm, venue's or source's facts. A form no seat links in this build is
//! served with `post: null`.

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use taji_brokerage::ProviderId;
use taji_plugin::vendor::{Env, LinkMethod, Seat};
use taji_plugin::{LinkDecl, LinkEnv, LinkKind, SignInDecl, SignInKind};
use taji_types::Venue;

/// A link verb's route and the fixed arguments the typed fields join; a
/// field never overrides one.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LinkPost")]
pub struct Post {
    /// The verb's path under `/verb/`, `link/venue/link`, `channels/link`, `voice/link` or `remote/link`.
    pub route: String,
    pub body: PostBody,
}

/// The fixed arguments of a link verb's post: the members its route takes,
/// those a form sets present and the rest absent.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
#[schemars(rename = "LinkPostBody")]
pub struct PostBody {
    /// `channels/link`: the channel's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// `link/venue/link`: `paper` or `live`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// `link/venue/link` on a Gateway's live form: `true`, the user's yes to a live link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<bool>,
    /// `link/plugin/oauth`: the plugin's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// `link/data/link` and `voice/link`: the provider's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// `link/venue/link`, `link/venue/start` and `link/venue/oauth`: the venue's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub venue: Option<String>,
}

/// `GET /read/link/forms`'s body.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Forms {
    pub forms: Vec<Form>,
}

/// One link form the sheet draws: its plugin's declaration, and what the
/// kernel posts when it is pressed.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LinkForm")]
pub struct Form {
    /// The plugin whose manifest declares it.
    pub plugin: String,
    #[serde(flatten)]
    pub decl: LinkDecl,
    /// The link verb and fixed arguments it posts, its typed fields joined;
    /// `null` where no seat links the form in this build.
    pub post: Option<Post>,
    /// The re-link off the sealed key, nothing typed.
    pub again: Option<Post>,
    /// The vault record `link.linking` and `link.last` name for it; none for
    /// a pasted data key, whose answer is its verdict.
    pub record: Option<String>,
    /// Its post only hands the sign-in to `taji-link`: the 200 is no verdict
    /// (`link.last` is), and no kernel link waits to be cancelled.
    pub handoff: bool,
    /// The hosts its sign-in sends the browser to (the window may open them);
    /// none for a form that types a key.
    pub opens: Vec<String>,
    /// The hosts its sign-in's key is sent to, its `[sign_in] hosts`; none
    /// for a form whose plugin declares no sign-in.
    pub hosts: Vec<String>,
}

/// Why `manifest`'s `[[link]]` forms cannot be served beside `held`'s: a form
/// id already served. A plugin holding one is refused whole, as a taken claim is.
pub fn refused<'a>(
    manifest: &taji_plugin::Manifest,
    held: impl Iterator<Item = &'a taji_plugin::Manifest>,
) -> Option<String> {
    let mut served: Vec<&str> = held
        .flat_map(|m| m.link.iter())
        .map(|decl| decl.form.as_str())
        .collect();
    // Its own forms in turn, so it cannot declare one twice either.
    for decl in &manifest.link {
        if served.contains(&decl.form.as_str()) {
            return Some(format!("[[link]] `{}` is already served", decl.form));
        }
        served.push(&decl.form);
    }
    None
}

/// `GET /read/link/forms`'s body.
#[must_use]
pub fn read(registry: &crate::plugin::Registry) -> Value {
    crate::wire::to_wire(Forms {
        forms: forms(registry),
    })
}

/// Every form this kernel serves: each manifest's whose plugin's `enabled()`
/// is `Ok`, by `Ties.listed`.
#[must_use]
pub fn forms(registry: &crate::plugin::Registry) -> Vec<Form> {
    let ties = taji_trading::hub::ties::build();
    let arms = registry.channels();
    let remote = registry.remote();
    let voices = registry.voices();
    let declared = (registry.enabled_manifests().into_iter())
        .flat_map(|m| m.link.into_iter().map(move |decl| (m.id.clone(), decl)));
    let mut all: Vec<(String, LinkDecl)> = declared.collect();
    all.sort_by_key(|(plugin, _)| ties.listed(plugin));
    let channels: Vec<&str> = arms.iter().map(|arm| arm.id()).collect();
    let voices: Vec<&str> = voices.iter().map(|arm| arm.id()).collect();
    all.into_iter()
        .map(|(plugin, decl)| {
            let (post, again, record, handoff) = seat(
                &plugin,
                &decl,
                &channels,
                &voices,
                remote.as_ref().map(|arm| arm.id()),
            );
            let sign_in = sign_in(registry, &plugin);
            let opens = (sign_in.as_ref().and_then(|decl| decl.authorize.as_deref()))
                .map(|url| crate::install::host_of(url).to_string())
                .into_iter()
                .collect();
            Form {
                plugin,
                decl,
                post,
                again,
                record,
                handoff,
                opens,
                hosts: sign_in.map(|decl| decl.hosts).unwrap_or_default(),
            }
        })
        .collect()
}

/// `plugin`'s declared sign-in, a venue's (its `Auth`) or a process plugin's
/// (`[sign_in]`).
fn sign_in(registry: &crate::plugin::Registry, plugin: &str) -> Option<SignInDecl> {
    let declared = (registry.vendors().auth(plugin)).and_then(|auth| auth.sign_in());
    declared.or_else(|| ProviderId::from_wire(plugin).and_then(crate::plugin::sign_in))
}

/// What `decl` posts, its sealed re-link, its vault record, and whether its
/// post only hands off: a channel's, a voice provider's or the remote-access arm's form by its arm, a venue's by its declared
/// facts, else a data provider's by what its source is seated on and the kind
/// it declares; a process plugin's form, by how its `[sign_in]` links.
fn seat(
    plugin: &str,
    decl: &LinkDecl,
    channels: &[&str],
    voices: &[&str],
    remote: Option<&str>,
) -> (Option<Post>, Option<Post>, Option<String>, bool) {
    let post = |route: &str, body: PostBody| {
        Some(Post {
            route: route.into(),
            body,
        })
    };
    let to = |venue: &str| PostBody {
        venue: Some(venue.into()),
        ..PostBody::default()
    };
    if channels.contains(&plugin) {
        return (
            post(
                "channels/link",
                PostBody {
                    channel: Some(plugin.into()),
                    ..PostBody::default()
                },
            ),
            None,
            None,
            false,
        );
    }
    if voices.contains(&plugin) {
        let body = PostBody {
            provider: Some(plugin.into()),
            ..PostBody::default()
        };
        return (post("voice/link", body), None, None, false);
    }
    if remote == Some(plugin) {
        return (post("remote/link", PostBody::default()), None, None, false);
    }
    if let Some(venue) = Venue::from_wire(plugin)
        && let Some(link) = taji_trading::venues::facts(venue).link
    {
        let env = decl.env.map(|env| match env {
            LinkEnv::Paper => Env::Paper,
            LinkEnv::Live => Env::Live,
        });
        let Some((env, record)) = env.and_then(|env| {
            taji_trading::config::key_record(env, venue).map(|record| (env, record))
        }) else {
            return (None, None, None, false);
        };
        let id = venue.wire();
        let facts = taji_trading::venues::facts(venue);
        return match link.method {
            LinkMethod::Key | LinkMethod::Login | LinkMethod::Gateway => {
                let body = PostBody {
                    env: Some(env.wire().into()),
                    // Connect on a Gateway's live form is the user's yes: the live-intent rule's `live`.
                    live: (link.method == LinkMethod::Gateway && env == Env::Live).then_some(true),
                    ..to(id)
                };
                (
                    post("link/venue/link", body),
                    None,
                    Some(record.into()),
                    false,
                )
            }
            LinkMethod::Oauth if facts.public_client => (
                post("link/venue/start", to(id)),
                None,
                Some(id.into()),
                false,
            ),
            LinkMethod::Oauth => {
                let oauth = || post("link/venue/oauth", to(id));
                let again = link.lapses_s.and_then(|_| oauth());
                (oauth(), again, Some(record.into()), false)
            }
        };
    }
    let provider = ProviderId::from_wire(plugin);
    let seated = provider.and_then(taji_trading::hub::seat);
    let signs_in = provider.and_then(crate::plugin::signs_in);
    match (decl.kind, seated, signs_in) {
        // `taji link <id>` opens the browser and posts the pair it captures as a data link.
        (LinkKind::Start, Some(Seat::Captured), _) => (
            post("link/venue/start", to(plugin)),
            None,
            Some(plugin.to_string()),
            true,
        ),
        (_, Some(Seat::Key { .. }), _) | (_, _, Some(SignInKind::Key)) => (
            post(
                "link/data/link",
                PostBody {
                    provider: Some(plugin.into()),
                    ..PostBody::default()
                },
            ),
            None,
            None,
            false,
        ),
        (_, _, Some(SignInKind::Oauth)) => (
            post(
                "link/plugin/oauth",
                PostBody {
                    plugin: Some(plugin.into()),
                    ..PostBody::default()
                },
            ),
            None,
            Some(plugin.to_string()),
            false,
        ),
        _ => (None, None, None, false),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use taji_plugin::{Build, FieldKind, Manifest, Plugin};

    use super::*;
    use crate::plugin::Registry;

    #[test]
    fn every_form_has_a_seat() {
        let all = forms(&crate::wire::fixture::composed());
        assert_eq!(all.len(), 20);
        let unseated: Vec<_> = all
            .iter()
            .filter(|f| f.post.is_none())
            .map(|f| &f.decl.form)
            .collect();
        assert!(
            unseated.is_empty(),
            "first-party forms with no seat: {unseated:?}"
        );
    }

    /// A form that types a key opens no host; a sign-in opens its `authorize` URL's bare one.
    #[test]
    fn a_form_opens_the_host_its_sign_in_sends_the_browser_to() {
        let all = forms(&crate::wire::fixture::composed());
        for form in all.iter().filter(|f| f.decl.kind == LinkKind::Fields) {
            assert!(
                form.opens.is_empty(),
                "{}: {:?}",
                form.decl.form,
                form.opens
            );
        }
        let oauth: Vec<_> = all
            .iter()
            .filter(|f| f.decl.kind == LinkKind::Oauth)
            .collect();
        assert!(!oauth.is_empty());
        for form in oauth {
            assert!(
                matches!(&form.opens[..], [host] if !host.contains('/') && !host.contains("://")),
                "{}: {:?}",
                form.decl.form,
                form.opens
            );
        }
    }

    /// A form serves the hosts its plugin's `[sign_in]` sends the key to; one
    /// whose plugin declares no sign-in serves none.
    #[test]
    fn a_form_serves_the_hosts_its_sign_in_sends_the_key_to() {
        let _guard = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (code, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = code.path().join("toy-f1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("bin"), "").unwrap();
        std::fs::write(
            dir.join("taji-plugin.toml"),
            r#"id = "toy-f1"
name = "Toy"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["bin"]

[[sources]]
id = "toy-f1"
reads = [{ class = "index", product = "quotes", span = "live", delay_s = 0 }]

[sign_in]
kind = "key"
hosts = ["api.toy.example", "stream.toy.example:8443"]

[[link]]
form = "toy-f1"
kind = "fields"
group = "Data"
title = "Toy"
lede = "Paste the key."
next = "Paste the key"
risk = "No money."
act = "Link"
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [{ name = "key", label = "API key", kind = "secret" }]
"#,
        )
        .unwrap();
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::new(&wake, Some(state.path()));
        registry.host(
            code.path(),
            state.path(),
            &Err(String::new()),
            &wake,
            |_| Ok(taji_host::Backend::Unsandboxed),
            crate::wire::ws::process_asks(Arc::default(), None, Arc::new(Vec::new)),
        );
        registry.add(Arc::new(Tailscale), &wake, None);
        let all = forms(&registry);
        let form = |id: &str| all.iter().find(|f| f.decl.form == id).unwrap();
        assert_eq!(
            serde_json::to_value(form("toy-f1")).unwrap()["hosts"],
            json!(["api.toy.example", "stream.toy.example:8443"])
        );
        assert!(form("tailscale").hosts.is_empty());
    }

    /// Every served `post` and `again`, its fields filled as the sheet fills
    /// them, is a body the link verb it names accepts.
    #[test]
    fn each_post_parses_as_its_link_verb() {
        for form in forms(&crate::wire::fixture::composed()) {
            let typed = form.decl.fields.iter().map(|f| {
                let value = match f.kind {
                    FieldKind::Url => f
                        .default
                        .clone()
                        .unwrap_or_else(|| "https://127.0.0.1:8182".into()),
                    FieldKind::Secret | FieldKind::Text => "x".into(),
                };
                (f.name.clone(), Value::String(value))
            });
            for (post, filled) in [(form.post.as_ref(), true), (form.again.as_ref(), false)] {
                let Some(post) = post else { continue };
                if post.route == "channels/link" || post.route == "remote/link" {
                    continue;
                }
                let mut body = serde_json::Map::new();
                if filled {
                    body.extend(typed.clone());
                }
                body.extend(
                    serde_json::to_value(&post.body)
                        .unwrap()
                        .as_object()
                        .unwrap()
                        .clone(),
                );
                let bytes = serde_json::to_vec(&body).unwrap();
                let parsed = if post.route == "voice/link" {
                    crate::wire::answers::ask::<crate::wire::voice::VoiceLink>(&bytes).is_ok()
                } else {
                    let (half, verb) = post
                        .route
                        .strip_prefix("link/")
                        .unwrap()
                        .split_once('/')
                        .unwrap();
                    matches!(crate::wire::link_verb(half, verb, &bytes), Some(Ok(_)))
                };
                assert!(
                    parsed,
                    "{} posts {body:?} to {}, which refuses it",
                    form.decl.form, post.route
                );
            }
        }
    }

    /// A registered venue's form posts by the facts it declares, with no
    /// first-party arm naming it.
    #[test]
    fn a_registered_venues_form_posts_by_its_facts() {
        use serde_json::Map;
        use taji_plugin::vendor::{Env, LinkFacts, LinkMethod, VenueFacts};
        use taji_trading::venues::standin::venue;

        fn declared(id: &str, env: &str) -> LinkDecl {
            let manifest = Manifest::parse(&format!(
                "id = \"{id}\"\nname = \"Hi\"\nversion = \"0.1.0\"\n[[link]]\nform = \"{id}\"\nenv = \"{env}\"\n\
                 kind = \"fields\"\ngroup = \"Brokerages\"\ntitle = \"Hi\"\nlede = \"Lede.\"\n\
                 next = \"Next\"\nrisk = \"Risk.\"\nact = \"Go\"\n\
                 brief = {{ why = \"Why.\", reads = \"Reads.\", never = \"Never.\", need = \"Need.\" }}\n"
            ));
            manifest.link.into_iter().next().expect("a form")
        }
        fn seated(
            id: &'static str,
            facts: &'static VenueFacts,
            env: &str,
        ) -> (Option<Post>, Option<Post>, Option<String>, bool) {
            let _registered = venue(id, facts);
            seat(id, &declared(id, env), &[], &[], None)
        }
        fn body(post: &Option<Post>) -> (&str, Value) {
            let post = post.as_ref().expect("a post");
            (
                post.route.as_str(),
                serde_json::to_value(&post.body).unwrap(),
            )
        }
        let named = |pairs: &[(&str, Value)]| {
            Value::Object(
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), v.clone()))
                    .collect::<Map<_, _>>(),
            )
        };

        static KEY: VenueFacts = VenueFacts {
            handle: "formkey",
            records: &[(Env::Paper, "form-key"), (Env::Live, "form-key-live")],
            link: Some(&LinkFacts::of(LinkMethod::Key)),
            ..VenueFacts::NONE
        };
        let (post, again, record, handoff) = seated("form-key", &KEY, "live");
        assert_eq!(
            body(&post),
            (
                "link/venue/link",
                named(&[("venue", json!("form-key")), ("env", json!("live"))])
            )
        );
        assert!(again.is_none() && !handoff);
        assert_eq!(record.as_deref(), Some("form-key-live"));

        static LOGIN: VenueFacts = VenueFacts {
            handle: "formlogin",
            records: &[(Env::Paper, "form-login")],
            link: Some(&LinkFacts::of(LinkMethod::Login)),
            ..VenueFacts::NONE
        };
        let (post, _, record, _) = seated("form-login", &LOGIN, "paper");
        assert_eq!(
            body(&post),
            (
                "link/venue/link",
                named(&[("venue", json!("form-login")), ("env", json!("paper"))])
            )
        );
        assert_eq!(record.as_deref(), Some("form-login"));
        assert!(
            seated("form-login", &LOGIN, "live").0.is_none(),
            "an env the venue has no record in has no seat"
        );

        static GATEWAY: VenueFacts = VenueFacts {
            handle: "formgateway",
            records: &[
                (Env::Paper, "form-gateway"),
                (Env::Live, "form-gateway-live"),
            ],
            link: Some(&LinkFacts::of(LinkMethod::Gateway)),
            ..VenueFacts::NONE
        };
        let (paper, _, _, _) = seated("form-gateway", &GATEWAY, "paper");
        let (live, _, record, _) = seated("form-gateway", &GATEWAY, "live");
        assert_eq!(
            body(&paper).1,
            named(&[("venue", json!("form-gateway")), ("env", json!("paper"))])
        );
        assert_eq!(
            body(&live).1,
            named(&[
                ("venue", json!("form-gateway")),
                ("env", json!("live")),
                ("live", json!(true)),
            ])
        );
        assert_eq!(record.as_deref(), Some("form-gateway-live"));

        static LAPSES: VenueFacts = VenueFacts {
            handle: "formlapses",
            records: &[(Env::Live, "form-lapses")],
            link: Some(&LinkFacts {
                lapses_s: Some(60),
                ..LinkFacts::of(LinkMethod::Oauth)
            }),
            ..VenueFacts::NONE
        };
        let (post, again, record, _) = seated("form-lapses", &LAPSES, "live");
        let oauth = (
            "link/venue/oauth",
            named(&[("venue", json!("form-lapses"))]),
        );
        assert_eq!(body(&post), oauth);
        assert_eq!(body(&again), oauth);
        assert_eq!(record.as_deref(), Some("form-lapses"));

        static FIXED: VenueFacts = VenueFacts {
            handle: "formfixed",
            records: &[(Env::Paper, "form-fixed")],
            link: Some(&LinkFacts::of(LinkMethod::Oauth)),
            ..VenueFacts::NONE
        };
        let (post, again, record, _) = seated("form-fixed", &FIXED, "paper");
        assert_eq!(body(&post).0, "link/venue/oauth");
        assert!(
            again.is_none(),
            "a sign-in that does not lapse has no re-link"
        );
        assert_eq!(record.as_deref(), Some("form-fixed"));

        static PUBLIC: VenueFacts = VenueFacts {
            handle: "formpublic",
            records: &[(Env::Live, "form-public-record")],
            public_client: true,
            link: Some(&LinkFacts::of(LinkMethod::Oauth)),
            ..VenueFacts::NONE
        };
        let (post, again, record, handoff) = seated("form-public", &PUBLIC, "live");
        assert_eq!(
            body(&post),
            (
                "link/venue/start",
                named(&[("venue", json!("form-public"))])
            )
        );
        assert!(again.is_none() && !handoff);
        assert_eq!(record.as_deref(), Some("form-public"));
    }

    struct Chat;
    #[async_trait::async_trait]
    impl taji_plugin::channel::Channel for Chat {
        fn id(&self) -> &'static str {
            "discord"
        }
        fn name(&self) -> &'static str {
            "Discord"
        }
        fn fields(&self) -> &'static [&'static str] {
            &["token"]
        }
        fn caps(&self) -> taji_plugin::channel::Caps {
            taji_plugin::channel::Caps {
                inbound: false,
                images: false,
                text_limit: 2000,
            }
        }
        async fn link(
            &self,
            secret: taji_plugin::channel::Secret,
            _report: &taji_plugin::report::Report,
        ) -> Result<taji_plugin::channel::Linked, taji_plugin::report::Failed> {
            Ok(taji_plugin::channel::Linked {
                secret,
                owner: None,
            })
        }
        async fn send(
            &self,
            _: &taji_plugin::channel::Secret,
            _: &str,
            _: &taji_plugin::channel::Outbound,
        ) -> Result<String, taji_plugin::report::Failed> {
            Ok(String::new())
        }
        async fn run(
            &self,
            _: taji_plugin::channel::Secret,
            _: taji_plugin::channel::Inbox,
        ) -> taji_plugin::report::Failed {
            unreachable!("inbound is off")
        }
    }

    /// Discord's real manifest over a stub arm: the channel and its form.
    struct Discord;
    impl Plugin for Discord {
        fn manifest(&self) -> Manifest {
            Manifest::parse(include_str!(
                "../../../../../plugins/discord/taji-plugin.toml"
            ))
        }
        fn build(&self, b: &mut Build) {
            b.channel(Chat);
            b.mark(include_bytes!("../../../../../plugins/discord/ui/mark.svg").as_slice());
        }
    }

    /// A channel's form posts the one `channels/link`, the fields beside `channel`.
    #[test]
    fn a_channel_form_posts_channels_link() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Discord), &wake, None);
        let all = forms(&registry);
        let form = all.iter().find(|f| f.decl.form == "discord").unwrap();
        let post = form.post.as_ref().expect("a post");
        assert_eq!(post.route, "channels/link");
        assert_eq!(
            serde_json::to_value(&post.body).unwrap(),
            json!({"channel": "discord"})
        );
        assert!(form.again.is_none() && form.record.is_none() && !form.handoff);
        let names: Vec<_> = form.decl.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["token"]);
    }

    /// OpenAI's real manifest over a stub voice arm.
    struct OpenAi;
    struct Speaks;
    #[async_trait::async_trait]
    impl taji_plugin::voice::Voice for Speaks {
        fn id(&self) -> &'static str {
            "openai"
        }
        fn name(&self) -> &'static str {
            "OpenAI"
        }
        fn fields(&self) -> &'static [&'static str] {
            &["key"]
        }
        fn format(&self) -> taji_plugin::voice::Format {
            unreachable!("never run")
        }
        fn voices(&self) -> &'static [taji_plugin::voice::Preset] {
            unreachable!("never run")
        }
        async fn link(
            &self,
            _: &taji_plugin::voice::Secret,
        ) -> Result<(), taji_plugin::report::Failed> {
            Ok(())
        }
        async fn run(
            &self,
            _: taji_plugin::voice::Secret,
            _: taji_plugin::voice::Setup,
            _: tokio::sync::mpsc::Receiver<taji_plugin::voice::Input>,
            _: tokio::sync::mpsc::Sender<taji_plugin::voice::Output>,
        ) -> Result<(), taji_plugin::report::Failed> {
            unreachable!("never run")
        }
    }
    impl Plugin for OpenAi {
        fn manifest(&self) -> Manifest {
            Manifest::parse(include_str!(
                "../../../../../plugins/openai/taji-plugin.toml"
            ))
        }
        fn build(&self, b: &mut Build) {
            b.voice(Speaks);
            b.mark(include_bytes!("../../../../../plugins/openai/ui/mark.svg").as_slice());
        }
    }

    /// A voice arm's form posts `voice/link` with its provider, the fields beside it.
    #[test]
    fn a_voice_form_posts_voice_link() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(OpenAi), &wake, None);
        let all = forms(&registry);
        let form = all.iter().find(|f| f.decl.form == "openai").unwrap();
        let post = form.post.as_ref().expect("a post");
        assert_eq!(post.route, "voice/link");
        assert_eq!(
            serde_json::to_value(&post.body).unwrap(),
            json!({"provider": "openai"})
        );
        assert!(form.again.is_none() && form.record.is_none() && !form.handoff);
    }

    /// Tailscale's real manifest over a stub remote-access arm, its
    /// `[[sidecars]]` row claimed and never started.
    struct Tailscale;
    struct Door;
    #[async_trait::async_trait]
    impl taji_plugin::remote::Remote for Door {
        fn id(&self) -> &'static str {
            "tailscale"
        }
        fn name(&self) -> &'static str {
            "Tailscale"
        }
        async fn link(
            &self,
            _: std::net::SocketAddr,
            _: &taji_plugin::report::Report,
        ) -> Result<taji_plugin::remote::Reached, taji_plugin::report::Failed> {
            unreachable!("never linked")
        }
        async fn run(
            &self,
            _: std::net::SocketAddr,
            _: &taji_plugin::report::Report,
        ) -> taji_plugin::report::Failed {
            unreachable!("never linked")
        }
        async fn unlink(&self) -> Result<(), taji_plugin::report::Failed> {
            Ok(())
        }
    }
    impl Plugin for Tailscale {
        fn manifest(&self) -> Manifest {
            Manifest::parse(include_str!(
                "../../../../../plugins/tailscale/taji-plugin.toml"
            ))
        }
        fn build(&self, b: &mut Build) {
            let _ = b.sidecar("tailscale");
            b.remote(Door);
            b.mark(include_bytes!("../../../../../plugins/tailscale/ui/mark.svg").as_slice());
        }
    }

    /// The remote-access arm's form posts `remote/link` with nothing beside it.
    #[test]
    fn the_remote_arms_form_posts_remote_link() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Tailscale), &wake, None);
        let all = forms(&registry);
        let form = all.iter().find(|f| f.decl.form == "tailscale").unwrap();
        let post = form.post.as_ref().expect("a post");
        assert_eq!(post.route, "remote/link");
        assert_eq!(serde_json::to_value(&post.body).unwrap(), json!({}));
        assert!(form.again.is_none() && form.record.is_none() && !form.handoff);
        assert!(form.opens.is_empty());
        let open = form.decl.after_open.as_ref().expect("after_open");
        assert_eq!(
            (open.to.as_str(), open.label.as_str()),
            (
                "https://login.tailscale.com/admin/machines",
                "Turn off key expiry"
            )
        );
    }

    /// A plugin `id` declaring these `[[link]]` forms.
    struct Declares(String, Vec<String>);
    impl Plugin for Declares {
        fn manifest(&self) -> Manifest {
            let Self(id, forms) = self;
            let tables: String = forms
                .iter()
                .map(|form| {
                    format!(
                        r#"
[[link]]
form = "{form}"
kind = "fields"
group = "Data"
title = "Hi"
lede = "Paste the key."
next = "Paste the key"
risk = "No money."
act = "Link"
brief = {{ why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }}
fields = [{{ name = "key", label = "API key", kind = "secret" }}]
"#
                    )
                })
                .collect();
            Manifest::parse(&format!(
                "id = \"{id}\"\nname = \"Hi\"\nversion = \"0.1.0\"\n{tables}"
            ))
        }
        fn build(&self, _: &mut Build) {}
    }

    fn admitted(registry: &mut Registry, id: &str, forms: &[&str]) -> Result<(), String> {
        let (wake, _lanes) = crate::data::wake_lanes();
        let forms = forms.iter().map(|f| (*f).to_string()).collect();
        registry.admit(
            Arc::new(Declares(id.into(), forms)),
            &wake,
            Default::default(),
        )
    }

    #[test]
    fn a_form_id_already_served_is_refused() {
        let mut registry = Registry::default();
        admitted(&mut registry, "hi", &["hi-paper"]).expect("the first");
        assert_eq!(
            admitted(&mut registry, "hi-paper", &["hi-paper"]),
            Err("plugin hi-paper: [[link]] `hi-paper` is already served".into())
        );
        assert_eq!(
            admitted(&mut registry, "ho", &["ho", "ho"]),
            Err("plugin ho: [[link]] `ho` is already served".into())
        );
        assert_eq!(
            forms(&registry)
                .iter()
                .filter(|f| f.decl.form == "hi-paper")
                .count(),
            1
        );
    }

    #[test]
    fn a_manifest_form_without_a_seat_serves_null() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(
            Arc::new(Declares("hi".into(), vec!["hi-paper".into()])),
            &wake,
            None,
        );
        let all = forms(&registry);
        let hi = all.last().unwrap();
        assert_eq!(
            (hi.plugin.as_str(), hi.decl.form.as_str()),
            ("hi", "hi-paper")
        );
        assert!(hi.post.is_none() && hi.again.is_none() && hi.record.is_none());
        assert_eq!(
            serde_json::to_value(hi).unwrap()["post"],
            Value::Null,
            "the read serves `post: null`"
        );
    }
}
