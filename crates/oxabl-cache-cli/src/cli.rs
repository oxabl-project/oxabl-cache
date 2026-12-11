//! The command line: flags, subcommands and their help.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

const EXIT_CODES: &str = "Exit codes: 0 done, 1 refused or failed, 2 usage or configuration error. \
Secrets are read from a file named by a flag, from OXABL_CACHE_TOKEN, OXABL_CACHE_IDENTITY and \
OXABL_CACHE_IDENTITY_PASSPHRASE, or for a passphrase from the terminal, never from arguments. A file named by a flag wins over the variable.";

#[derive(Parser)]
#[command(name = "oxabl-cache", version, about = "The oxabl-cache member command line", after_help = EXIT_CODES)]
pub struct Cli {
    /// The repository whose .oxabl/cache.toml names the cache; default: the nearest one above
    /// the current directory.
    #[arg(long, global = true, value_name = "DIR")]
    pub repo: Option<PathBuf>,
    /// The member identity file; default: the identity string in OXABL_CACHE_IDENTITY, else
    /// $XDG_CONFIG_HOME/oxabl-cache/identity.
    #[arg(long, global = true, value_name = "PATH")]
    pub identity_file: Option<PathBuf>,
    /// A file holding the identity file's passphrase; default: OXABL_CACHE_IDENTITY_PASSPHRASE,
    /// else the passphrase is asked on the terminal.
    #[arg(long, global = true, value_name = "PATH")]
    pub passphrase_file: Option<PathBuf>,
    /// A file holding an API token; default: OXABL_CACHE_TOKEN, else the stored login session.
    #[arg(long, global = true, value_name = "PATH")]
    pub token_file: Option<PathBuf>,
    /// Where roster state and the login session live; default: $XDG_STATE_HOME/oxabl-cache.
    #[arg(long, global = true, value_name = "DIR")]
    pub state_dir: Option<PathBuf>,
    /// PEM file of extra trusted CA certificates, added to the system roots.
    #[arg(long, global = true, value_name = "PATH")]
    pub ca_file: Option<PathBuf>,
    /// ci, developer or read-only; default: read-only when CI is set, else developer.
    #[arg(long, global = true, value_enum)]
    pub mode: Option<ModeArg>,
    /// Print JSON instead of text.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ModeArg {
    Ci,
    Developer,
    ReadOnly,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum RoleArg {
    Ci,
    Developer,
    Reader,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum CiSystemRole {
    /// Reads and writes trusted entries.
    Ci,
    /// Reads trusted entries and never writes.
    Reader,
}

#[derive(Subcommand)]
pub enum Command {
    /// Create and inspect member identities.
    #[command(subcommand)]
    Identity(IdentityCommand),
    /// Create the first roster of a cache that exists with this owner's key registered.
    Init(InitArgs),
    /// Add or remove members.
    #[command(subcommand)]
    Member(MemberCommand),
    /// Start a new epoch for all current members.
    Rotate {
        /// Mark every entry of an older epoch dead.
        #[arg(long)]
        purge: bool,
    },
    /// Change the owners of the roster.
    #[command(subcommand)]
    Owner(OwnerCommand),
    /// Create, list and revoke the tenant's API tokens; needs a tenant:admin token.
    #[command(subcommand)]
    Token(TokenCommand),
    /// Administer the tenant: issuers, sign-in, access policies, and reads of its users,
    /// grants and policies. Needs a tenant:admin credential; a member is refused.
    Tenant(TenantArgs),
    /// List this cache's join requests; approving them is `approve`. Needs cache:admin.
    #[command(subcommand)]
    JoinRequests(JoinRequestsCommand),
    /// A cache's customer webhooks: HTTPS receivers of its events. Needs cache:admin.
    Webhook(WebhookArgs),
    /// Print the `.oxabl/cache.toml` that pins a cache, as the server describes it: owner keys,
    /// roster version and `[login]` with its client id. Needs a tenant:admin credential. The
    /// `[login]` table needs oxabl-cache-client 0.4.0 or later; older clients refuse the file.
    CacheToml(CacheTomlArgs),
    /// Set up a system that is not a person, as one step.
    #[command(subcommand)]
    Onboard(OnboardCommand),
    /// Print a one-line invite that lets a person join this cache from the desktop app.
    Invite(InviteArgs),
    /// Ask to join this cache: sign in through the browser and file a request for this device.
    Join(JoinArgs),
    /// Verify pending join requests and add the devices a rule admits; needs an owner identity.
    /// A request must carry the loopback client id `[login]` pins: `loopback_client_id`, else
    /// `client_id`, else `oxabl-cache:<tenant>`.
    Approve(ApproveArgs),
    /// Log in with a device code and store a session. Needs a repository's `.oxabl/cache.toml`,
    /// or `--server` and `--tenant`.
    Login(LoginArgs),
    /// Revoke the stored session and delete it.
    Logout(LogoutArgs),
    /// Show the mode, the principal, the roster, the epoch and the quota, or why the cache is off.
    Status,
    /// Train and publish the compression dictionary.
    #[command(subcommand)]
    Dict(DictCommand),
    /// Fetch and fully verify a random sample of trusted entries.
    Verify(VerifyArgs),
    /// Fetch one key into a stage directory.
    Fetch(FetchArgs),
    /// Store one key from files on disk.
    Put(PutArgs),
}

#[derive(Subcommand)]
pub enum IdentityCommand {
    /// Create an identity and print its public descriptor.
    New(IdentityNewArgs),
    /// Keep the identity file's passphrase in the operating system's keyring, so nothing asks
    /// for it again.
    Remember,
    /// Remove the identity file's passphrase from the keyring.
    Forget,
}

#[derive(Args)]
pub struct IdentityNewArgs {
    /// Where the passphrase-protected identity file goes; default: the identity file path.
    #[arg(long, value_name = "PATH")]
    pub file: Option<PathBuf>,
    /// Write the identity string to this file instead, for a CI secret store; no passphrase
    /// file is made unless --file is given too.
    #[arg(long, value_name = "PATH")]
    pub secret_out: Option<PathBuf>,
}

#[derive(Args)]
pub struct InitArgs {
    /// The cache server URL.
    #[arg(long, env = "OXABL_CACHE_SERVER")]
    pub server: String,
    /// The tenant id, t_….
    #[arg(long)]
    pub tenant: String,
    /// The cache id, c_….
    #[arg(long)]
    pub cache: String,
    /// The owner's label in the roster.
    #[arg(long)]
    pub label: String,
    /// The client id the owner's ID token was minted for, when it is not `oxabl-cache:<tenant>`.
    #[arg(long, env = "OXABL_CACHE_OIDC_CLIENT_ID")]
    pub client_id: Option<String>,
    /// The device flow's own client id, which the owner's ID token may also carry.
    #[arg(long, value_name = "ID")]
    pub device_client_id: Option<String>,
    /// The loopback flow's own client id, which the owner's ID token may also carry.
    #[arg(long, value_name = "ID")]
    pub loopback_client_id: Option<String>,
}

#[derive(Subcommand)]
pub enum MemberCommand {
    /// Add a member in the current epoch.
    Add {
        /// The member's public descriptor, from `identity new`.
        descriptor: String,
        #[arg(long)]
        label: String,
        #[arg(long, value_enum)]
        role: RoleArg,
    },
    /// Remove a member and start a new epoch without them.
    Remove {
        label: String,
        /// Mark every entry of an older epoch dead.
        #[arg(long)]
        purge: bool,
    },
}

#[derive(Subcommand)]
pub enum TokenCommand {
    /// Create a token and write its secret to a file; the secret is never printed.
    Create {
        /// A file holding a tenant:admin token of the cache's tenant.
        #[arg(long, value_name = "PATH")]
        admin_token_file: PathBuf,
        /// What the token may do, separated by commas: read, write:personal, write:trusted,
        /// cache:admin or tenant:admin. Cache scopes apply to this repository's cache only.
        #[arg(long, value_delimiter = ',', required = true)]
        scopes: Vec<String>,
        /// A label for the token list.
        #[arg(long)]
        name: String,
        /// Where the secret goes; the file must not exist and gets mode 0600.
        #[arg(long, value_name = "PATH")]
        out: PathBuf,
        /// The lifetime; default and longest: set by the server.
        #[arg(long, value_name = "N")]
        expires_in_days: Option<u32>,
    },
    /// List the tenant's tokens, revoked ones included.
    List {
        /// A file holding a tenant:admin token of the cache's tenant.
        #[arg(long, value_name = "PATH")]
        admin_token_file: PathBuf,
    },
    /// Revoke a token at once.
    Revoke {
        /// The token id from `token create` or `token list`.
        id: String,
        /// A file holding a tenant:admin token of the cache's tenant.
        #[arg(long, value_name = "PATH")]
        admin_token_file: PathBuf,
    },
}

#[derive(Subcommand)]
pub enum OnboardCommand {
    /// Give a CI system its own identity, its place in the roster and a token for this cache.
    Ci(OnboardCiArgs),
}

#[derive(Args)]
pub struct OnboardCiArgs {
    /// The system's label in the roster and in the token list.
    #[arg(long)]
    pub name: String,
    #[arg(long, value_enum, default_value = "ci")]
    pub role: CiSystemRole,
    /// The token's lifetime; default and longest: set by the server.
    #[arg(long, value_name = "N")]
    pub expires_in_days: Option<u32>,
    /// A file holding a tenant:admin token of the cache's tenant.
    #[arg(long, value_name = "PATH")]
    pub admin_token_file: PathBuf,
    /// The directory for the two secret files, OXABL_CACHE_IDENTITY and OXABL_CACHE_TOKEN; they
    /// must not exist and get mode 0600.
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
}

#[derive(Subcommand)]
pub enum OwnerCommand {
    /// Add an owner; their identity cosigns the roster.
    Add {
        /// The new owner's public descriptor.
        descriptor: String,
        #[arg(long)]
        label: String,
        /// The new owner's identity file, whose key co-signs the roster.
        #[arg(long, value_name = "PATH")]
        cosign_identity_file: PathBuf,
        /// A file holding the passphrase of the cosigning identity file.
        #[arg(long, value_name = "PATH")]
        cosign_passphrase_file: Option<PathBuf>,
    },
    /// Remove an owner, by label or `ed25519:` key, and start a new epoch without them.
    Remove {
        owner: String,
        /// Mark every entry of an older epoch dead.
        #[arg(long)]
        purge: bool,
    },
    /// Keep this owner identity in an owner vault on the server, under a new passphrase that is
    /// shown once, so the dashboard can approve joins with it. The vault pins the `[login]`
    /// issuer and loopback client id of `.oxabl/cache.toml` (`loopback_client_id`, else
    /// `client_id`); run it again after that id changes there, to re-pin.
    Vault,
}

#[derive(Args)]
pub struct JoinArgs {
    /// The identity provider's issuer URL; default: `[login] issuer` of `.oxabl/cache.toml`.
    #[arg(long, env = "OXABL_CACHE_OIDC_ISSUER")]
    pub issuer: Option<String>,
    /// The client id at the issuer, which the ID token's audience must match; default:
    /// `[login] loopback_client_id`, else `[login] client_id`, else the loopback client the
    /// server names for the issuer, else `oxabl-cache:<tenant>`.
    #[arg(long, env = "OXABL_CACHE_OIDC_CLIENT_ID")]
    pub client_id: Option<String>,
}

#[derive(Args)]
pub struct ApproveArgs {
    /// Admit people whose ID token carries a claim value, as `<claim>=<value>[:reader|developer]`
    /// (default role `reader`), such as `groups=/oxabl-readers`. Repeatable; the first match wins.
    #[arg(long = "admit", value_name = "RULE")]
    pub admit: Vec<String>,
    /// Keep running, one pass every `--interval` seconds.
    #[arg(long)]
    pub watch: bool,
    /// Seconds between passes with `--watch`.
    #[arg(long, default_value_t = 15, value_parser = clap::value_parser!(u64).range(5..=3600))]
    pub interval: u64,
}

#[derive(Args)]
pub struct InviteArgs {
    /// The name the invite shows, such as the codebase.
    #[arg(long)]
    pub name: String,
    /// The identity provider's issuer URL people sign in at. Without it and `--client-id`,
    /// people join with an access token instead.
    #[arg(long, env = "OXABL_CACHE_OIDC_ISSUER", requires = "client_id")]
    pub issuer: Option<String>,
    /// The public client id people sign in as.
    #[arg(long, env = "OXABL_CACHE_OIDC_CLIENT_ID", requires = "issuer")]
    pub client_id: Option<String>,
    /// The device flow's own client id, when the issuer needs one for the device login.
    #[arg(long, value_name = "ID", requires = "issuer")]
    pub device_client_id: Option<String>,
    /// The loopback flow's own client id, when the issuer needs one for the browser join.
    #[arg(long, value_name = "ID", requires = "issuer")]
    pub loopback_client_id: Option<String>,
}

/// The tenant and server of a session. A repository's `.oxabl/cache.toml` names them; without
/// one, both flags do. With one, a flag that differs from the file is refused: login and logout
/// in a repository act on the session the repository's commands use.
#[derive(Args)]
pub struct SessionTarget {
    /// The cache server URL; default: OXABL_CACHE_SERVER, else the repository's
    /// `.oxabl/cache.toml`. Without a repository, it or OXABL_CACHE_SERVER is required.
    #[arg(long)]
    pub server: Option<String>,
    /// The tenant id, t_…; default: the repository's `.oxabl/cache.toml`. Without a
    /// repository, it is required.
    #[arg(long)]
    pub tenant: Option<String>,
}

#[derive(Args)]
pub struct LogoutArgs {
    #[command(flatten)]
    pub target: SessionTarget,
}

#[derive(Args)]
pub struct LoginArgs {
    #[command(flatten)]
    pub target: SessionTarget,
    /// The identity provider's issuer URL; default: `[login] issuer` of `.oxabl/cache.toml`.
    /// Without a repository, the issuer the server names for the tenant.
    #[arg(long, env = "OXABL_CACHE_OIDC_ISSUER")]
    pub issuer: Option<String>,
    /// The client id registered with the issuer for the device grant; default:
    /// `[login] device_client_id` of `.oxabl/cache.toml`, else `[login] client_id`, else the
    /// device client the server names for the issuer, else `oxabl-cache:<tenant>`. Without a
    /// repository, the last two.
    #[arg(long, env = "OXABL_CACHE_OIDC_CLIENT_ID")]
    pub client_id: Option<String>,
}

#[derive(Subcommand)]
pub enum DictCommand {
    /// Train a dictionary from a directory of outputs and report what it gains.
    Train {
        #[arg(long, value_name = "DIR")]
        outputs: PathBuf,
        /// Publish it as the cache's dictionary when it gains at least 1.3x; needs ci mode.
        #[arg(long)]
        publish: bool,
    },
}

#[derive(Args)]
pub struct VerifyArgs {
    /// How many entries to fetch; at most 1,000 unless --keys is given.
    #[arg(long, value_name = "N")]
    pub sample: usize,
    /// A file of compile keys, one 64-digit hex key per line, to draw the sample from; without
    /// it the server names the sample.
    #[arg(long, value_name = "PATH")]
    pub keys: Option<PathBuf>,
}

#[derive(Args)]
pub struct FetchArgs {
    /// The compile key, 64 hex digits.
    #[arg(long)]
    pub key: String,
    /// The directory to install into.
    #[arg(long, value_name = "DIR")]
    pub stage: PathBuf,
    /// An artifact path the entry must hold; repeat for each. The entry's paths must equal the set.
    #[arg(long, value_name = "PATH")]
    pub expect: Vec<String>,
}

#[derive(Args)]
pub struct PutArgs {
    /// The compile key, 64 hex digits.
    #[arg(long)]
    pub key: String,
    /// `<artifact path>=<file on disk>`; repeat for each file of the set.
    #[arg(long = "file", value_name = "ARTIFACT=PATH", required = true)]
    pub files: Vec<String>,
}

#[derive(Args)]
pub struct TargetArgs {
    /// A file holding the API token the command needs: tenant:admin for `tenant` and
    /// `cache-toml`, cache:admin for `webhook`; default: the credential every command uses
    /// (`--token-file`, OXABL_CACHE_TOKEN, else the stored login session).
    #[arg(long, global = true, value_name = "PATH")]
    pub admin_token_file: Option<PathBuf>,
    /// The cache server URL; default: the repository's `.oxabl/cache.toml`. With `--tenant`,
    /// no repository is needed.
    #[arg(long, global = true, env = "OXABL_CACHE_SERVER")]
    pub server: Option<String>,
    /// The tenant id, t_…; default: the repository's `.oxabl/cache.toml`.
    #[arg(long, global = true)]
    pub tenant: Option<String>,
}

#[derive(Args)]
pub struct TenantArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    #[command(subcommand)]
    pub command: TenantCommand,
}

#[derive(Subcommand)]
pub enum TenantCommand {
    /// The issuers whose ID tokens the tenant accepts.
    #[command(subcommand)]
    Issuer(IssuerCommand),
    /// The issuer and client ids the tenant's people sign in with.
    #[command(subcommand)]
    SignIn(SignInCommand),
    /// Which claim value signs a person in, and what they get.
    #[command(subcommand)]
    AccessPolicy(AccessPolicyCommand),
    /// A cache of the tenant: its own hard quota.
    #[command(subcommand)]
    Cache(TenantCacheCommand),
    /// List the tenant's users.
    Users,
    /// List the grants of the tenant's principals.
    Grants,
    /// List the workload trust policies of CI systems.
    Policies,
}

#[derive(Subcommand)]
pub enum TenantCacheCommand {
    /// The cache's hard quota. Without one of its own, a cache follows the tenant's hard
    /// quota, so a change of the tenant's applies to it at once.
    #[command(subcommand)]
    Quota(CacheQuotaCommand),
}

#[derive(Subcommand)]
pub enum CacheQuotaCommand {
    /// Show the hard quota in force and whether it is the cache's own.
    Show {
        /// The cache id, c_…; default: the repository's cache.
        #[arg(long)]
        cache: Option<String>,
    },
    /// Give the cache its own hard quota, more than 0 and at most the tenant's. When the
    /// tenant's quota is later lowered below it, the tenant's is in force.
    Set {
        /// The size: bytes, or an integer with KiB, MiB, GiB or TiB, such as 50GiB.
        size: String,
        /// The cache id, c_…; default: the repository's cache.
        #[arg(long)]
        cache: Option<String>,
    },
    /// Remove the cache's own hard quota: it follows the tenant's again.
    Clear {
        /// The cache id, c_…; default: the repository's cache.
        #[arg(long)]
        cache: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ShapeArg {
    Github,
    Gitlab,
    Custom,
}

#[derive(Subcommand)]
pub enum IssuerCommand {
    /// List the registered issuers, with the audiences and required claim of each.
    List,
    /// Register an issuer after the server vetted it; the identical registration again is a
    /// no-op.
    Add {
        /// The issuer URL, https.
        issuer: String,
        /// How CI tokens name a repository; default: custom.
        #[arg(long, value_enum)]
        shape: Option<ShapeArg>,
        /// An immutable claim of a custom issuer, such as `sub`; repeatable.
        #[arg(long = "id-claim", value_name = "CLAIM")]
        id_claims: Vec<String>,
        /// Restrict the issuer to one organization, as `<claim>=<value>`, such as
        /// `hd=example.com` for Google. A shared issuer (Google, GitLab.com, GitHub Actions,
        /// the Entra ID consumer tenant) is refused without it.
        #[arg(long, value_name = "CLAIM=VALUE")]
        required_claim: Option<String>,
    },
    /// Remove an issuer; this revokes the sessions opened through it.
    Remove { issuer: String },
}

#[derive(Subcommand)]
pub enum SignInCommand {
    /// Show the sign-in issuer and client id, and the client of each flow, or that there is
    /// none.
    Show,
    /// Set the sign-in pair. It needs a fresh ID token for the pair as proof: by default the
    /// command signs you in at the issuer with a device code and uses that token.
    Set(SignInSetArgs),
    /// Clear the sign-in and release its client id.
    Clear,
    /// The own client id of the device flow (`login`) or the loopback flow (`join`), for an
    /// issuer that needs one client per kind of app.
    #[command(subcommand)]
    Client(SignInClientCommand),
}

#[derive(Clone, Copy, ValueEnum)]
pub enum FlowArg {
    /// The device login, `oxabl-cache login`.
    Device,
    /// The browser sign-in with a loopback redirect, `oxabl-cache join`.
    Loopback,
}

#[derive(Subcommand)]
pub enum SignInClientCommand {
    /// Set a flow's own client id. By default the command proves it at once with a sign-in as
    /// that client (a device code for `device`, the browser for `loopback`), which also tests
    /// the secret.
    Set(SignInClientSetArgs),
    /// Remove a flow's own client id: the flow uses the sign-in's client id again, and the old
    /// one stays reserved for this tenant for 14 days.
    Clear {
        #[arg(long, value_enum)]
        flow: FlowArg,
    },
}

#[derive(Args)]
pub struct SignInClientSetArgs {
    #[arg(long, value_enum)]
    pub flow: FlowArg,
    /// The client id of the flow's registration at the sign-in issuer.
    #[arg(long)]
    pub client_id: String,
    /// A file holding the client's secret, for an installed-app client whose issuer documents
    /// the secret as not confidential. The server hands it to anyone who reads the tenant's
    /// sign-in settings. Never a web client's secret.
    #[arg(long, value_name = "PATH", conflicts_with = "no_client_secret")]
    pub client_secret_file: Option<PathBuf>,
    /// Remove the flow's client secret. Without this and `--client-secret-file`, a secret stays
    /// while the client id stays.
    #[arg(long)]
    pub no_client_secret: bool,
    /// Name the client id without a sign-in: it waits, pending, for your first `login`
    /// (device) or `join` (loopback) within 24 hours. Neither the id nor the secret is tested.
    #[arg(long)]
    pub pending: bool,
}

#[derive(Args)]
pub struct SignInSetArgs {
    /// The identity provider's issuer URL; default: the tenant's current sign-in issuer.
    #[arg(long)]
    pub issuer: Option<String>,
    /// The client id of the tenant's registration at the issuer.
    #[arg(long)]
    pub client_id: String,
    /// A file holding an ID token of the issuer for the client id, at most 10 minutes old,
    /// instead of a device sign-in.
    #[arg(long, value_name = "PATH")]
    pub id_token_file: Option<PathBuf>,
    /// Set the issuer's required claim, as `<claim>=<value>`; the proof must carry the value.
    #[arg(long, value_name = "CLAIM=VALUE", conflicts_with = "no_required_claim")]
    pub required_claim: Option<String>,
    /// Remove the issuer's required claim; the server refuses it on a shared issuer. Without
    /// this and `--required-claim`, the stored claim stays and the proof must carry it.
    #[arg(long)]
    pub no_required_claim: bool,
}

#[derive(Subcommand)]
pub enum AccessPolicyCommand {
    /// List the access policies; the server never shows their values.
    List,
    /// Create an access policy; the identical one again is a no-op.
    Add {
        /// The policy's name.
        name: String,
        /// The registered issuer whose tokens it reads; default: the sign-in issuer.
        #[arg(long)]
        issuer: Option<String>,
        /// The claim and value that admit a person, as `<claim>=<value>`, such as
        /// `groups=/oxabl-readers`.
        #[arg(long, value_name = "CLAIM=VALUE")]
        claim: String,
        /// The caches it grants access to, c_…; repeatable; default: this repository's cache.
        #[arg(long)]
        cache: Vec<String>,
        /// read, write:personal or both, separated by commas.
        #[arg(long, value_delimiter = ',', required = true)]
        scopes: Vec<String>,
    },
    /// Delete an access policy; sessions it granted run to their end.
    Remove { name: String },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum JoinStateArg {
    Pending,
    Approved,
    Rejected,
}

#[derive(Subcommand)]
pub enum JoinRequestsCommand {
    /// List the requests of the last 14 days, oldest first; none of it is verified.
    List {
        #[arg(long, value_enum, default_value = "pending")]
        state: JoinStateArg,
    },
}

#[derive(Args)]
pub struct WebhookArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    /// The cache id, c_…; default: the repository's cache.
    #[arg(long, global = true)]
    pub cache: Option<String>,
    #[command(subcommand)]
    pub command: WebhookCommand,
}

#[derive(Subcommand)]
pub enum WebhookCommand {
    /// List the cache's webhooks: id, host, events, state, last status and failures. Never the
    /// secret or the full URL.
    List,
    /// Add a webhook. The server returns its secret once: it goes to --secret-out and is never
    /// printed. The full URL is printed once, here.
    Add {
        /// The receiver, an https URL on port 443 that is not a private address.
        url: String,
        /// The events it hears of, separated by commas: join_request.created, quota.warning,
        /// quota.full; default: all of them.
        #[arg(long, value_delimiter = ',')]
        events: Option<Vec<String>>,
        /// Where the secret goes; the file must not exist and gets mode 0600.
        #[arg(long, value_name = "PATH")]
        secret_out: PathBuf,
    },
    /// Enable a webhook that failed for three days and was disabled.
    Enable {
        /// The id from `webhook add` or `webhook list`, w_….
        id: String,
    },
    /// Delete a webhook and its undelivered deliveries.
    Remove {
        /// The id from `webhook add` or `webhook list`, w_….
        id: String,
    },
}

#[derive(Args)]
pub struct CacheTomlArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    /// The cache id, c_…; default: the repository's cache.
    #[arg(long)]
    pub cache: Option<String>,
    /// The address people's clients reach, an origin; default: the server address.
    #[arg(long, value_name = "URL")]
    pub public_url: Option<String>,
}
