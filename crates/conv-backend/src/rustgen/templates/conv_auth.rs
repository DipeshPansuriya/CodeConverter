//! Login as the original app does it with ASP.NET Core: the JwtBearer check of
//! HS256, HS384 and HS512 tokens, the 401 and 403 answers, what `[Authorize]`
//! asks, writing tokens, and the password values of ASP.NET Core Identity.
//! Where this module and ASP.NET differ, this module refuses.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use serde::de::{Deserialize, Deserializer, Error as _, MapAccess, Visitor};
use serde_json::Value;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use subtle::ConstantTimeEq;

pub const NAME_CLAIM: &str = "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/name";
pub const ROLE_CLAIM: &str = "http://schemas.microsoft.com/ws/2008/06/identity/claims/role";

/// No token longer than this is read.
const LONGEST_TOKEN: usize = 256 * 1024;
/// The shortest key that signs or checks anything (HS256).
const SHORTEST_KEY: usize = 32;

/// The signing key. It is never shown.
#[derive(Clone)]
pub struct Key(Vec<u8>);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(hidden)")
    }
}

/// How the source turns the setting into bytes.
#[derive(Debug, Clone, Copy)]
pub enum Encoding {
    Base64,
    Utf8,
}

impl Key {
    /// A key that stands in the code of the original. An algorithm takes no
    /// key shorter than its hash, so a short one accepts nothing.
    pub fn constant(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// The start check of the app: too short, too few distinct bytes, the
    /// placeholder text in it, or one pattern repeated.
    pub fn weak(
        &self,
        shortest: usize,
        distinct: usize,
        placeholder: &str,
        repeated: bool,
    ) -> bool {
        let bytes = &self.0;
        let pattern = |period: usize| (period..bytes.len()).all(|i| bytes[i] == bytes[i % period]);
        bytes.len() < shortest
            || bytes.iter().collect::<std::collections::HashSet<_>>().len() < distinct
            || String::from_utf8_lossy(bytes).contains(placeholder)
            || (repeated && (1..=bytes.len() / 2).any(pattern))
    }

    /// The key from the settings, for the start of the app. There is no
    /// default, and the message never holds the value.
    pub fn from_setting(
        name: &str,
        value: Option<&str>,
        encoding: Encoding,
    ) -> Result<Self, String> {
        let value = value.filter(|v| !v.is_empty());
        let value = value.ok_or_else(|| format!("the setting {name} (signing key) is not set"))?;
        let bytes = match encoding {
            Encoding::Utf8 => value.as_bytes().to_vec(),
            Encoding::Base64 => STANDARD
                .decode(value)
                .map_err(|_| format!("the setting {name} (signing key) is not base64"))?,
        };
        if bytes.len() < SHORTEST_KEY {
            return Err(format!(
                "the setting {name} (signing key) is shorter than {SHORTEST_KEY} bytes"
            ));
        }
        Ok(Self(bytes))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Hs256,
    Hs384,
    Hs512,
}

impl Algorithm {
    fn name(self) -> &'static str {
        match self {
            Self::Hs256 => "HS256",
            Self::Hs384 => "HS384",
            Self::Hs512 => "HS512",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::Hs256, Self::Hs384, Self::Hs512]
            .into_iter()
            .find(|a| a.name() == name)
    }

    fn length(self) -> usize {
        match self {
            Self::Hs256 => 32,
            Self::Hs384 => 48,
            Self::Hs512 => 64,
        }
    }

    /// The signature, or none where the key is too short for the algorithm.
    fn sign(self, key: &Key, input: &[u8]) -> Option<Vec<u8>> {
        fn with<M: Mac + KeyInit>(key: &[u8], input: &[u8]) -> Option<Vec<u8>> {
            let mut mac = <M as KeyInit>::new_from_slice(key).ok()?;
            mac.update(input);
            Some(mac.finalize().into_bytes().to_vec())
        }
        if key.0.len() < self.length() {
            return None;
        }
        match self {
            Self::Hs256 => with::<Hmac<Sha256>>(&key.0, input),
            Self::Hs384 => with::<Hmac<Sha384>>(&key.0, input),
            Self::Hs512 => with::<Hmac<Sha512>>(&key.0, input),
        }
    }
}

/// What a 401 says.
#[derive(Debug, Clone)]
pub enum Challenge {
    /// The `WWW-Authenticate` header of JwtBearer; `details` is
    /// `IncludeErrorDetails`.
    Bearer { details: bool },
    /// An `OnChallenge` of the app that writes a fixed answer.
    Fixed {
        status: u16,
        content_type: &'static str,
        body: &'static str,
    },
}

/// The `TokenValidationParameters` and events of the source.
#[derive(Debug, Clone)]
pub struct Options {
    pub key: Key,
    /// `ValidAlgorithms`; none means every algorithm of the key.
    pub algorithms: Option<&'static [Algorithm]>,
    /// `ValidIssuer`; none only where `ValidateIssuer` is false.
    pub issuer: Option<String>,
    /// `ValidAudience`; none only where `ValidateAudience` is false.
    pub audience: Option<String>,
    pub require_expiry: bool,
    pub validate_lifetime: bool,
    pub skew_seconds: i64,
    pub map_inbound: bool,
    pub name_claim: &'static str,
    pub role_claim: &'static str,
    /// An `OnMessageReceived` that takes the token after this word.
    pub prefix: Option<&'static str>,
    pub challenge: Challenge,
}

impl Options {
    /// The defaults of ASP.NET. Issuer and audience are still to be set.
    pub fn new(key: Key) -> Self {
        Self {
            key,
            algorithms: None,
            issuer: Some(String::new()),
            audience: Some(String::new()),
            require_expiry: true,
            validate_lifetime: true,
            skew_seconds: 300,
            map_inbound: true,
            name_claim: NAME_CLAIM,
            role_claim: ROLE_CLAIM,
            prefix: None,
            challenge: Challenge::Bearer { details: true },
        }
    }
}

/// Who calls: the claims of a token that passed. Put into the scope of the
/// request for the accessor of the current user.
#[derive(Debug, Clone)]
pub struct Principal {
    claims: Vec<(String, String)>,
    name_claim: &'static str,
    role_claim: &'static str,
}

impl Principal {
    pub fn claims(&self) -> &[(String, String)] {
        &self.claims
    }

    /// `FindAll`: the exact type, as the claims identity of .NET 8 and later
    /// finds it. An older one ignores case, so this never finds more.
    pub fn all<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a str> {
        self.claims
            .iter()
            .filter(move |(t, _)| t == kind)
            .map(|(_, v)| v.as_str())
    }

    /// `FindFirst(..)?.Value`.
    pub fn first<'a>(&'a self, kind: &'a str) -> Option<&'a str> {
        self.all(kind).next()
    }

    pub fn name(&self) -> Option<&str> {
        self.first(self.name_claim)
    }

    pub fn is_in_role(&self, role: &str) -> bool {
        self.all(self.role_claim).any(|v| v == role)
    }
}

/// One thing a policy or an `[Authorize]` asks. All of them must hold.
#[derive(Debug, Clone, Copy)]
pub enum Requirement {
    Authenticated,
    /// One of these roles.
    Role(&'static [&'static str]),
    /// A claim of this type, with one of the values where any are named.
    Claim(&'static str, &'static [&'static str]),
}

impl Requirement {
    fn holds(self, user: &Principal) -> bool {
        match self {
            Self::Authenticated => true,
            Self::Role(roles) => roles.iter().any(|r| user.is_in_role(r)),
            // `ClaimsAuthorizationRequirement` finds the type in any casing.
            Self::Claim(kind, values) => user
                .claims()
                .iter()
                .filter(|(t, _)| t.eq_ignore_ascii_case(kind))
                .any(|(_, v)| values.is_empty() || values.contains(&v.as_str())),
        }
    }
}

/// A refusal, as it goes on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub www_authenticate: Option<String>,
    pub content_type: Option<&'static str>,
    pub body: String,
}

/// Why there is no user.
enum Refused {
    /// The request brought no token.
    NoToken,
    /// The token did not pass; the text of JwtBearer, where it has one.
    Token(Option<String>),
}

const BAD: Refused = Refused::Token(None);

fn described(text: &str) -> Refused {
    // The text goes into a header: nothing that could end or change it.
    let safe = text
        .chars()
        .all(|c| (c == ' ' || c.is_ascii_graphic()) && c != '"' && c != '\\');
    Refused::Token(safe.then(|| text.to_owned()))
}

/// The check of a route: the user, or the answer of ASP.NET. `headers` are the
/// values of every `Authorization` header, `now_ms` the time in milliseconds.
/// Only for a route that asks something (`needs` is not empty).
pub fn authorize(
    options: &Options,
    needs: &[Requirement],
    headers: &[&[u8]],
    now_ms: i64,
) -> Result<Principal, Answer> {
    let refused = match authenticate(options, headers, now_ms) {
        Ok(user) if !needs.is_empty() && needs.iter().all(|n| n.holds(&user)) => return Ok(user),
        Ok(_) => {
            return Err(Answer {
                status: 403,
                www_authenticate: None,
                content_type: None,
                body: String::new(),
            });
        }
        Err(refused) => refused,
    };
    Err(challenge(options, refused))
}

/// The answer to a token that passed and that `OnTokenValidated` refused.
pub fn rejected(options: &Options) -> Answer {
    challenge(options, BAD)
}

fn challenge(options: &Options, refused: Refused) -> Answer {
    match options.challenge {
        Challenge::Fixed {
            status,
            content_type,
            body,
        } => Answer {
            status,
            www_authenticate: None,
            content_type: Some(content_type),
            body: body.to_owned(),
        },
        Challenge::Bearer { details } => {
            let header = match refused {
                Refused::Token(text) if details => match text {
                    Some(text) => {
                        format!("Bearer error=\"invalid_token\", error_description=\"{text}\"")
                    }
                    None => "Bearer error=\"invalid_token\"".to_owned(),
                },
                _ => "Bearer".to_owned(),
            };
            Answer {
                status: 401,
                www_authenticate: Some(header),
                content_type: None,
                body: String::new(),
            }
        }
    }
}

/// The user of a request that asks nothing: the one of a token that passed,
/// else nobody. A token that does not pass changes nothing.
pub fn identify(options: &Options, headers: &[&[u8]], now_ms: i64) -> Option<Principal> {
    authenticate(options, headers, now_ms).ok()
}

/// One key as ASP.NET reads it: the environment, then `appsettings.<env>.json`,
/// then `appsettings.json` in the working folder. No message holds a value.
pub fn setting(key: &str) -> Result<Option<String>, String> {
    let variable = key.replace(':', "__");
    for (name, value) in std::env::vars_os() {
        if name.to_string_lossy().eq_ignore_ascii_case(&variable) {
            let text = value.into_string().map(Some);
            return text.map_err(|_| format!("{variable} is not text"));
        }
    }
    let environment = std::env::var("ASPNETCORE_ENVIRONMENT")
        .or_else(|_| std::env::var("DOTNET_ENVIRONMENT"))
        .unwrap_or_else(|_| "Production".to_owned());
    for file in [
        format!("appsettings.{environment}.json"),
        "appsettings.json".to_owned(),
    ] {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let json: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("{file} cannot be read (line {})", e.line()))?;
        let found = key.split(':').try_fold(&json, |at, name| {
            let members = at.as_object()?;
            members
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        });
        if let Some(found) = found.and_then(Value::as_str) {
            return Ok(Some(found.to_owned()));
        }
    }
    Ok(None)
}

/// The text after `word`, which is compared without regard to case.
fn after<'a>(value: &'a str, word: &str) -> Option<&'a str> {
    let start = value.get(..word.len())?;
    start
        .eq_ignore_ascii_case(word)
        .then(|| value[word.len()..].trim())
}

fn authenticate(options: &Options, headers: &[&[u8]], now_ms: i64) -> Result<Principal, Refused> {
    // Several headers are one value with commas, as `ToString()` makes it.
    let value = headers.join(&b","[..]);
    let value = std::str::from_utf8(&value).map_err(|_| BAD)?;
    let taken = options
        .prefix
        .and_then(|word| after(value, word))
        .filter(|t| !t.is_empty());
    let token = taken
        .or_else(|| after(value, "Bearer "))
        .filter(|t| !t.is_empty())
        .ok_or(Refused::NoToken)?;
    check(options, token, now_ms)
}

/// The members of a JSON object in their order; a name twice is refused.
struct Members(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Members;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Members, A::Error> {
                let mut seen = std::collections::HashSet::new();
                let mut members = Vec::new();
                while let Some((name, value)) = map.next_entry::<String, Value>()? {
                    if !seen.insert(name.clone()) {
                        return Err(A::Error::custom("a name stands twice"));
                    }
                    members.push((name, value));
                }
                Ok(Members(members))
            }
        }
        from.deserialize_map(Read)
    }
}

impl Members {
    fn get(&self, name: &str) -> Option<&Value> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// A time in seconds since 1970. Anything but a number is refused.
    fn time(&self, name: &str) -> Result<Option<i64>, Refused> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        seconds(value).map(Some).ok_or(BAD)
    }
}

/// The last second of the year 9999.
const LAST_SECOND: i64 = 253_402_300_799;

fn seconds(value: &Value) -> Option<i64> {
    let number = value.as_number()?;
    let whole = match number.as_i64() {
        Some(whole) => whole,
        None => number.as_f64()? as i64,
    };
    Some(whole.max(0))
}

fn part(text: &str) -> Result<Members, Refused> {
    let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| BAD)?;
    serde_json::from_slice(&bytes).map_err(|_| BAD)
}

fn check(options: &Options, token: &str, now_ms: i64) -> Result<Principal, Refused> {
    if token.len() > LONGEST_TOKEN {
        return Err(BAD);
    }
    let parts: Vec<&str> = token.split('.').collect();
    let [head, body, signature] = parts[..] else {
        return Err(BAD);
    };
    let header = part(head)?;
    let payload = part(body)?;

    if signature.is_empty() {
        return Err(described("The signature is invalid"));
    }
    let unsigned = || described("The signature key was not found");
    let algorithm = header
        .get("alg")
        .and_then(Value::as_str)
        .and_then(Algorithm::named)
        .filter(|a| options.algorithms.is_none_or(|allowed| allowed.contains(a)))
        .ok_or_else(unsigned)?;
    let input = &token.as_bytes()[..head.len() + 1 + body.len()];
    let expected = algorithm.sign(&options.key, input).ok_or_else(unsigned)?;
    let given = URL_SAFE_NO_PAD.decode(signature).map_err(|_| unsigned())?;
    if !bool::from(expected.ct_eq(&given)) {
        return Err(unsigned());
    }
    // Extensions that must be understood: none is.
    if header.get("crit").is_some() {
        return Err(BAD);
    }

    if options.validate_lifetime {
        lifetime(options, &payload, now_ms)?;
    }
    if let Some(wanted) = &options.audience {
        audience(wanted, &payload)?;
    }
    if let Some(wanted) = &options.issuer {
        let found = match payload.get("iss") {
            None => "",
            Some(Value::String(found)) => found,
            Some(_) => return Err(BAD),
        };
        if found != wanted || wanted.is_empty() {
            return Err(described(&format!("The issuer '{found}' is invalid")));
        }
    }
    Ok(principal(options, &payload))
}

fn lifetime(options: &Options, payload: &Members, now_ms: i64) -> Result<(), Refused> {
    let expires = payload.time("exp")?;
    let not_before = payload.time("nbf")?;
    if expires.is_none() && options.require_expiry {
        return Err(described("The token has no expiration"));
    }
    let skew = options.skew_seconds.saturating_mul(1000);
    if let (Some(from), Some(to)) = (not_before, expires)
        && from > to
    {
        return Err(described(&format!(
            "The token lifetime is invalid; NotBefore: '{}', Expires: '{}'",
            written(from),
            written(to)
        )));
    }
    if let Some(from) = not_before
        && from.saturating_mul(1000) > now_ms.saturating_add(skew)
    {
        return Err(described(&format!(
            "The token is not valid before '{}'",
            written(from)
        )));
    }
    if let Some(to) = expires
        && to.saturating_mul(1000) < now_ms.saturating_sub(skew)
    {
        return Err(described(&format!(
            "The token expired at '{}'",
            written(to)
        )));
    }
    Ok(())
}

/// A time as .NET writes it in the invariant culture: `MM/dd/yyyy HH:mm:ss`.
fn written(seconds: i64) -> String {
    let seconds = seconds.min(LAST_SECOND);
    let (day, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days to a date in the Gregorian calendar, counted from 1 March of year 0.
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{month:02}/{d:02}/{year:04} {:02}:{:02}:{:02}",
        time / 3600,
        time % 3600 / 60,
        time % 60
    )
}

fn audience(wanted: &str, payload: &Members) -> Result<(), Refused> {
    let found: Vec<&str> = match payload.get("aud") {
        None => Vec::new(),
        Some(Value::String(one)) => vec![one],
        Some(Value::Array(many)) => many
            .iter()
            .map(|v| v.as_str().ok_or(BAD))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(BAD),
    };
    if !wanted.is_empty() && found.contains(&wanted) {
        return Ok(());
    }
    let mut named = found.join(", ");
    if named.is_empty() {
        named = "empty".to_owned();
    }
    Err(described(&format!("The audience '{named}' is invalid")))
}

/// The claim type that `MapInboundClaims` gives a short name.
pub fn inbound(name: &str) -> &str {
    match name {
        "actort" => "http://schemas.xmlsoap.org/ws/2009/09/identity/claims/actor",
        "birthdate" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/dateofbirth",
        "email" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/emailaddress",
        "family_name" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/surname",
        "gender" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/gender",
        "given_name" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/givenname",
        "nameid" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/nameidentifier",
        "sub" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/nameidentifier",
        "website" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/webpage",
        "unique_name" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/name",
        "oid" => "http://schemas.microsoft.com/identity/claims/objectidentifier",
        "scp" => "http://schemas.microsoft.com/identity/claims/scope",
        "tid" => "http://schemas.microsoft.com/identity/claims/tenantid",
        "acr" => "http://schemas.microsoft.com/claims/authnclassreference",
        "adfs1email" => "http://schemas.xmlsoap.org/claims/EmailAddress",
        "adfs1upn" => "http://schemas.xmlsoap.org/claims/UPN",
        "amr" => "http://schemas.microsoft.com/claims/authnmethodsreferences",
        "authmethod" => {
            "http://schemas.microsoft.com/ws/2008/06/identity/claims/authenticationmethod"
        }
        "certapppolicy" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/applicationpolicy"
        }
        "certauthoritykeyidentifier" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/authoritykeyidentifier"
        }
        "certbasicconstraints" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/basicconstraints"
        }
        "certeku" => "http://schemas.microsoft.com/2012/12/certificatecontext/extension/eku",
        "certissuer" => "http://schemas.microsoft.com/2012/12/certificatecontext/field/issuer",
        "certissuername" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/field/issuername"
        }
        "certkeyusage" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/keyusage"
        }
        "certnotafter" => "http://schemas.microsoft.com/2012/12/certificatecontext/field/notafter",
        "certnotbefore" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/field/notbefore"
        }
        "certpolicy" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/certificatepolicy"
        }
        "certpublickey" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/rsa",
        "certrawdata" => "http://schemas.microsoft.com/2012/12/certificatecontext/field/rawdata",
        "certserialnumber" => {
            "http://schemas.microsoft.com/ws/2008/06/identity/claims/serialnumber"
        }
        "certsignaturealgorithm" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/field/signaturealgorithm"
        }
        "certsubject" => "http://schemas.microsoft.com/2012/12/certificatecontext/field/subject",
        "certsubjectaltname" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/san"
        }
        "certsubjectkeyidentifier" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/subjectkeyidentifier"
        }
        "certsubjectname" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/field/subjectname"
        }
        "certtemplateinformation" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/certificatetemplateinformation"
        }
        "certtemplatename" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/extension/certificatetemplatename"
        }
        "certthumbprint" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/thumbprint",
        "certx509version" => {
            "http://schemas.microsoft.com/2012/12/certificatecontext/field/x509version"
        }
        "clientapplication" => {
            "http://schemas.microsoft.com/2012/01/requestcontext/claims/x-ms-client-application"
        }
        "clientip" => "http://schemas.microsoft.com/2012/01/requestcontext/claims/x-ms-client-ip",
        "clientuseragent" => {
            "http://schemas.microsoft.com/2012/01/requestcontext/claims/x-ms-client-user-agent"
        }
        "commonname" => "http://schemas.xmlsoap.org/claims/CommonName",
        "denyonlyprimarygroupsid" => {
            "http://schemas.microsoft.com/ws/2008/06/identity/claims/denyonlyprimarygroupsid"
        }
        "denyonlyprimarysid" => {
            "http://schemas.microsoft.com/ws/2008/06/identity/claims/denyonlyprimarysid"
        }
        "denyonlysid" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/denyonlysid",
        "devicedispname" => "http://schemas.microsoft.com/2012/01/devicecontext/claims/displayname",
        "deviceid" => "http://schemas.microsoft.com/2012/01/devicecontext/claims/identifier",
        "deviceismanaged" => "http://schemas.microsoft.com/2012/01/devicecontext/claims/ismanaged",
        "deviceostype" => "http://schemas.microsoft.com/2012/01/devicecontext/claims/ostype",
        "deviceosver" => "http://schemas.microsoft.com/2012/01/devicecontext/claims/osversion",
        "deviceowner" => "http://schemas.microsoft.com/2012/01/devicecontext/claims/userowner",
        "deviceregid" => "http://schemas.microsoft.com/2012/01/devicecontext/claims/registrationid",
        "endpointpath" => {
            "http://schemas.microsoft.com/2012/01/requestcontext/claims/x-ms-endpoint-absolute-path"
        }
        "forwardedclientip" => {
            "http://schemas.microsoft.com/2012/01/requestcontext/claims/x-ms-forwarded-client-ip"
        }
        "group" => "http://schemas.xmlsoap.org/claims/Group",
        "groupsid" => "http://schemas.microsoft.com/ws/2008/06/identity/claims/groupsid",
        "idp" => "http://schemas.microsoft.com/identity/claims/identityprovider",
        "insidecorporatenetwork" => {
            "http://schemas.microsoft.com/ws/2012/01/insidecorporatenetwork"
        }
        "isregistereduser" => {
            "http://schemas.microsoft.com/2012/01/devicecontext/claims/isregistereduser"
        }
        "ppid" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/privatepersonalidentifier",
        "primarygroupsid" => {
            "http://schemas.microsoft.com/ws/2008/06/identity/claims/primarygroupsid"
        }
        "primarysid" => "http://schemas.microsoft.com/ws/2008/06/identity/claims/primarysid",
        "proxy" => "http://schemas.microsoft.com/2012/01/requestcontext/claims/x-ms-proxy",
        "pwdchgurl" => "http://schemas.microsoft.com/ws/2012/01/passwordchangeurl",
        "pwdexpdays" => "http://schemas.microsoft.com/ws/2012/01/passwordexpirationdays",
        "pwdexptime" => "http://schemas.microsoft.com/ws/2012/01/passwordexpirationtime",
        "relyingpartytrustid" => {
            "http://schemas.microsoft.com/2012/01/requestcontext/claims/relyingpartytrustid"
        }
        "role" => "http://schemas.microsoft.com/ws/2008/06/identity/claims/role",
        "roles" => "http://schemas.microsoft.com/ws/2008/06/identity/claims/role",
        "upn" => "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/upn",
        "winaccountname" => {
            "http://schemas.microsoft.com/ws/2008/06/identity/claims/windowsaccountname"
        }
        _ => name,
    }
}

fn principal(options: &Options, payload: &Members) -> Principal {
    fn text(name: &str, value: &Value) -> Option<String> {
        match value {
            Value::String(text) => Some(text.clone()),
            Value::Bool(flag) => Some(flag.to_string()),
            Value::Null => Some(String::new()),
            Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
            Value::Number(_) if matches!(name, "exp" | "nbf" | "iat") => {
                seconds(value).map(|s| s.to_string())
            }
            // No certain text for another number, an object or a list in a list.
            _ => None,
        }
    }
    let mut claims = Vec::new();
    for (name, value) in &payload.0 {
        let kind = if options.map_inbound {
            inbound(name)
        } else {
            name
        };
        let values = match value {
            Value::Array(many) => many.iter().collect(),
            one => vec![one],
        };
        for value in values {
            if let Some(value) = text(name, value) {
                claims.push((kind.to_owned(), value));
            }
        }
    }
    Principal {
        claims,
        name_claim: options.name_claim,
        role_claim: options.role_claim,
    }
}

/// A token with these claims in this order; a name written again joins the
/// first one as a list, as `JwtPayload` does. None where the key is too short.
pub fn write_token(
    algorithm: Algorithm,
    key: &Key,
    key_id: Option<&str>,
    claims: &[(&str, Value)],
) -> Option<String> {
    let quoted = |text: &str| Value::String(text.to_owned()).to_string();
    let kid = key_id.map_or_else(String::new, |k| format!("\"kid\":{},", quoted(k)));
    let header = format!("{{\"alg\":\"{}\",{kid}\"typ\":\"JWT\"}}", algorithm.name());
    let mut members: Vec<(&str, Vec<&Value>)> = Vec::new();
    for (name, value) in claims {
        match members.iter_mut().find(|(n, _)| n == name) {
            Some((_, values)) => values.push(value),
            None => members.push((name, vec![value])),
        }
    }
    let members: Vec<String> = members
        .iter()
        .map(|(name, values)| {
            let value = match values[..] {
                [one] => one.to_string(),
                _ => {
                    let all: Vec<String> = values.iter().map(|v| v.to_string()).collect();
                    format!("[{}]", all.join(","))
                }
            };
            format!("{}:{value}", quoted(name))
        })
        .collect();
    let input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header),
        URL_SAFE_NO_PAD.encode(format!("{{{}}}", members.join(",")))
    );
    let signature = algorithm.sign(key, input.as_bytes())?;
    Some(format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

/// What a password check says (`PasswordVerificationResult`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verified {
    Failed,
    Success,
    /// Right, and to be hashed again (`SuccessRehashNeeded`).
    Rehash,
}

/// The `PasswordHasher` of ASP.NET Core Identity in its version 3 mode.
#[derive(Debug, Clone, Copy)]
pub struct Identity {
    /// `IterationCount`; 100 000 where the source sets none.
    pub iterations: u32,
}

const SHORTEST_PART: usize = 16;

fn derive(prf: u32, password: &[u8], salt: &[u8], rounds: u32, length: usize) -> Option<Vec<u8>> {
    let mut out = vec![0; length];
    match prf {
        0 => pbkdf2::pbkdf2_hmac::<Sha1>(password, salt, rounds, &mut out),
        1 => pbkdf2::pbkdf2_hmac::<Sha256>(password, salt, rounds, &mut out),
        2 => pbkdf2::pbkdf2_hmac::<Sha512>(password, salt, rounds, &mut out),
        _ => return None,
    }
    Some(out)
}

impl Identity {
    /// Checks a password against a stored value of version 2 or 3. The
    /// algorithm, rounds and salt length are those of the value.
    pub fn verify(&self, stored: &str, password: &str) -> Verified {
        self.matching(stored, password).unwrap_or(Verified::Failed)
    }

    fn matching(&self, stored: &str, password: &str) -> Option<Verified> {
        let stored: String = stored
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let bytes = STANDARD.decode(stored).ok()?;
        let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let (prf, rounds, salt, subkey) = match bytes.first()? {
            0 if bytes.len() == 49 => (0, 1000, &bytes[1..17], &bytes[17..]),
            1 => {
                let (prf, rounds, length) = (number(1)?, number(5)?, number(9)? as usize);
                if length < SHORTEST_PART || length > bytes.len().checked_sub(13)? {
                    return None;
                }
                (prf, rounds, &bytes[13..13 + length], &bytes[13 + length..])
            }
            _ => return None,
        };
        if rounds == 0
            || rounds > i32::MAX as u32
            || !(SHORTEST_PART..=1024).contains(&subkey.len())
        {
            return None;
        }
        let actual = derive(prf, password.as_bytes(), salt, rounds, subkey.len())?;
        if !bool::from(actual.ct_eq(subkey)) {
            return None;
        }
        let old = bytes[0] == 0 || rounds < self.iterations || prf != 2;
        Some(if old {
            Verified::Rehash
        } else {
            Verified::Success
        })
    }

    /// A new stored value: version 3, HMAC-SHA512, 16 bytes of salt, 32 of key.
    /// Empty, which no password matches, if the system gives no random bytes.
    pub fn hash(&self, password: &str) -> String {
        // From the system, as `RandomNumberGenerator` gives it to .NET.
        let mut salt = [0; 16];
        if getrandom::fill(&mut salt).is_err() {
            return String::new();
        }
        let rounds = self.iterations.max(1);
        let subkey = derive(2, password.as_bytes(), &salt, rounds, 32).unwrap_or_default();
        let mut bytes = vec![1];
        for number in [2, rounds, 16] {
            bytes.extend_from_slice(&number.to_be_bytes());
        }
        bytes.extend_from_slice(&salt);
        bytes.extend_from_slice(&subkey);
        STANDARD.encode(bytes)
    }
}

/// A stored value made as HMAC-SHA512, with a key of the code, over the
/// password bytes followed by the salt. Which rows are checked this way is the
/// caller's to say, as in the source.
pub fn salted_hmac_sha512(key: &[u8], password: &str, salt: &[u8], stored: &[u8]) -> bool {
    let Ok(mut mac) = <Hmac<Sha512> as KeyInit>::new_from_slice(key) else {
        return false;
    };
    mac.update(password.as_bytes());
    mac.update(salt);
    bool::from(mac.finalize().into_bytes().as_slice().ct_eq(stored))
}
