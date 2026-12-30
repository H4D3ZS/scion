//! Checks a signed payload of the App Store, step by step as Apple describes it.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use rustls_pki_types::{CertificateDer, UnixTime};
use scion_store_contract::Environment;
use scion_store_contract::apple::{Renewal, Transaction, environment};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use webpki::ring::{ECDSA_P256_SHA256, ECDSA_P256_SHA384, ECDSA_P384_SHA256, ECDSA_P384_SHA384};
use webpki::{EndEntityCert, KeyUsage, anchor_from_trusted_cert};

use super::notification::{AppData, Notification};
use crate::der::has_extension;
use crate::{Doubt, Wrong};

/// Apple Root CA - G3, from <https://www.apple.com/certificateauthority/>, SHA-256
/// `63343abfb89a6a03ebb57e9b3f5fa7be7c4f5c756f3017b3a8c488c3653e9179`. The root that a message brings along is not used.
const APPLE_ROOT: &[u8] = include_bytes!("../../roots/AppleRootCA-G3.cer");

/// `1.2.840.113635.100.6.2.1`: Apple's intermediate for its developer services.
const INTERMEDIATE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x63, 0x64, 0x06, 0x02, 0x01];
/// `1.2.840.113635.100.6.11.1`: a certificate that signs purchases.
const SIGNS_PURCHASES: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x63, 0x64, 0x06, 0x0b, 0x01];

/// Longer than anything Apple sends. A notification with its two payloads is about 12 KB.
const LONGEST: usize = 256 * 1024;

/// At which time the certificates have to be good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// At this one, in milliseconds since 1970. For what Apple sends by itself, which it has just signed.
    Now(u64),
    /// At the one that the message was signed. **For what a phone hands in**: StoreKit can keep a transaction for longer than the
    /// certificate that signed it is good, and somebody paid for it. Apple's own library does the same when it does not ask
    /// whether a certificate was taken back; [`Verifier::asking_revocation`] asks.
    Signed,
}

/// What Apple's service for certificates says. It takes a request over the network, so the server asks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revocation {
    /// They are good.
    Good,
    /// One was taken back.
    Revoked,
    /// It did not answer. The payload is then *inconclusive*.
    NoAnswer,
}

type AskRevocation = Box<dyn Fn(&[&[u8]]) -> Revocation + Send + Sync>;

/// Checks what Apple signed for one app.
pub struct Verifier {
    root: Vec<u8>,
    bundle_id: String,
    app_apple_id: Option<u64>,
    accepts: Vec<Environment>,
    xcode: Vec<Vec<u8>>,
    revocation: Option<AskRevocation>,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    #[serde(default)]
    x5c: Vec<String>,
}

/// What every payload says about itself.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Claims {
    signed_date: Option<u64>,
}

/// What of an app transaction is needed here.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct AppTransaction {
    bundle_id: String,
    app_transaction_id: Option<String>,
}

impl Verifier {
    /// For the app with this bundle id, and its number in App Store Connect.
    ///
    /// It takes production **and the sandbox**: TestFlight buys there, and so does App Review. The [`Book`](crate::book::Book)
    /// keeps the two apart.
    #[must_use]
    pub fn new(bundle_id: impl Into<String>, app_apple_id: u64) -> Self {
        Self {
            root: APPLE_ROOT.to_vec(),
            bundle_id: bundle_id.into(),
            app_apple_id: Some(app_apple_id),
            accepts: vec![Environment::Production, Environment::Sandbox],
            xcode: Vec::new(),
            revocation: None,
        }
    }

    /// Trusts this root in place of Apple's, for a test that signs its own payloads.
    #[must_use]
    pub fn with_root(mut self, certificate: &[u8]) -> Self {
        certificate.clone_into(&mut self.root);
        self
    }

    /// Takes payloads of these worlds and no others.
    #[must_use]
    pub fn accepting(mut self, environments: &[Environment]) -> Self {
        environments.clone_into(&mut self.accepts);
        self
    }

    /// Also takes what this Xcode signs, by its certificate from `x5c`. **For a developer's own server only**: a purchase
    /// in Xcode costs nothing.
    #[must_use]
    pub fn trusting_xcode(mut self, certificate: &[u8]) -> Self {
        self.xcode.push(certificate.to_vec());
        self.accepts.push(Environment::Xcode);
        self
    }

    /// Asks whether the certificates were taken back. It is given the signer's and the intermediate one.
    #[must_use]
    pub fn asking_revocation(mut self, ask: impl Fn(&[&[u8]]) -> Revocation + Send + Sync + 'static) -> Self {
        self.revocation = Some(Box::new(ask));
        self
    }

    /// A transaction: from a phone, from the API, or from a notification.
    ///
    /// # Errors
    /// [`Doubt::Failed`] when it is not Apple's or not this app's, [`Doubt::Inconclusive`] when nobody can tell now.
    pub fn transaction(&self, jws: &str, at: At) -> Result<Transaction, Doubt> {
        let transaction: Transaction = self.payload(jws, at)?;
        self.is_ours(&transaction.bundle_id, &transaction.environment)?;
        Ok(transaction)
    }

    /// What happens next to a subscription. It does not name the app, so it is only believed beside its transaction.
    ///
    /// # Errors
    /// As [`Self::transaction`].
    pub fn renewal(&self, jws: &str, at: At) -> Result<Renewal, Doubt> {
        let renewal: Renewal = self.payload(jws, at)?;
        self.is_accepted(&renewal.environment)?;
        Ok(renewal)
    }

    /// The `signedPayload` of a notification, with the transaction and the renewal in it, which are signed too.
    ///
    /// # Errors
    /// As [`Self::transaction`].
    pub fn notification(&self, signed_payload: &str, at: At) -> Result<Notification, Doubt> {
        let mut notification: Notification = self.payload(signed_payload, at)?;
        if let Some(data) = &mut notification.app_data {
            self.is_ours(&data.bundle_id, &data.environment)?;
            self.is_this_app(data.app_apple_id)?;
            data.customer = self.customer(data, at);
        }
        if let Some(data) = &mut notification.data {
            self.is_ours(&data.bundle_id, &data.environment)?;
            self.is_this_app(data.app_apple_id)?;
            data.transaction = data.signed_transaction_info.as_deref().map(|jws| self.transaction(jws, at)).transpose()?;
            data.renewal = data.signed_renewal_info.as_deref().map(|jws| self.renewal(jws, at)).transpose()?;
        }
        Ok(notification)
    }

    /// Whose app it is. Without an answer the notification is still Apple's, and somebody has to see it.
    fn customer(&self, data: &AppData, at: At) -> Option<String> {
        let app: AppTransaction = self.payload(data.signed_app_transaction_info.as_deref()?, at).ok()?;
        (app.bundle_id == self.bundle_id).then_some(app.app_transaction_id).flatten()
    }

    /// The number is absent in the sandbox.
    fn is_this_app(&self, theirs: Option<u64>) -> Result<(), Doubt> {
        match (theirs, self.app_apple_id) {
            (Some(theirs), Some(ours)) if theirs != ours => Err(Wrong::App(theirs.to_string()).into()),
            _ => Ok(()),
        }
    }

    fn is_ours(&self, bundle_id: &str, environment: &str) -> Result<(), Doubt> {
        if bundle_id != self.bundle_id {
            return Err(Wrong::App(bundle_id.to_owned()).into());
        }
        self.is_accepted(environment)
    }

    fn is_accepted(&self, name: &str) -> Result<(), Doubt> {
        let environment = environment(name);
        if self.accepts.contains(&environment) { Ok(()) } else { Err(Wrong::Environment(environment).into()) }
    }

    /// The payload, read only after everything around it was checked.
    fn payload<T: DeserializeOwned>(&self, jws: &str, at: At) -> Result<T, Doubt> {
        if jws.len() > LONGEST {
            return Err(Wrong::Form("it is too long").into());
        }
        let mut parts = jws.split('.');
        let (Some(header), Some(payload), Some(signature), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
            return Err(Wrong::Form("it does not have three parts").into());
        };
        let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).map_err(|_| Doubt::from(Wrong::Form("a part is not base64url")));
        let head: Header = serde_json::from_slice(&decode(header)?).map_err(|_| Doubt::from(Wrong::Form("the header cannot be read")))?;
        if head.alg != "ES256" {
            return Err(Wrong::Algorithm.into());
        }
        let chain: Vec<Vec<u8>> = head.x5c.iter().map(|text| STANDARD.decode(text)).collect::<Result<_, _>>().map_err(|_| Doubt::from(Wrong::Form("a certificate is not base64")))?;
        let signature = as_der(&decode(signature)?).ok_or(Doubt::Failed(Wrong::Form("the signature does not have 64 bytes")))?;
        let signed = &jws.as_bytes()[..header.len() + 1 + payload.len()];
        let body = decode(payload)?;

        let [signer, rest @ ..] = chain.as_slice() else { return Err(Wrong::Form("it has no certificate").into()) };
        let signer_der = CertificateDer::from(signer.as_slice());
        let signer = EndEntityCert::try_from(&signer_der).map_err(|e| Doubt::from(Wrong::Chain(e.to_string())))?;
        // What the message says about its own time counts only if its signature is right, so that comes first.
        signer.verify_signature(ECDSA_P256_SHA256, signed, &signature).map_err(|_| Doubt::from(Wrong::Signature))?;
        match rest {
            // Xcode signs with one certificate of its own.
            [] if self.xcode.iter().any(|known| known == signer_der.as_ref()) => {}
            [] => return Err(Wrong::Environment(Environment::Xcode).into()),
            [intermediate, _root] => self.is_apples(&signer, &signer_der, intermediate, time(at, &body)?)?,
            _ => return Err(Wrong::Form("it does not have three certificates").into()),
        }
        serde_json::from_slice(&body).map_err(|_| Wrong::Form("the payload cannot be read").into())
    }

    fn is_apples(&self, signer: &EndEntityCert<'_>, signer_der: &[u8], intermediate: &[u8], time: UnixTime) -> Result<(), Doubt> {
        let chain = |e: webpki::Error| Doubt::from(Wrong::Chain(e.to_string()));
        let root = CertificateDer::from(self.root.as_slice());
        let root = anchor_from_trusted_cert(&root).map_err(chain)?;
        let algorithms = [ECDSA_P256_SHA256, ECDSA_P256_SHA384, ECDSA_P384_SHA256, ECDSA_P384_SHA384];
        let between = [CertificateDer::from(intermediate)];
        // Apple's certificate names no purpose of the usual kind. One of a web server does, and is refused below.
        signer.verify_for_usage(&algorithms, &[root], &between, time, KeyUsage::client_auth(), None, None).map_err(chain)?;
        if !has_extension(signer_der, SIGNS_PURCHASES) || !has_extension(intermediate, INTERMEDIATE) {
            return Err(Wrong::Purpose.into());
        }
        match self.revocation.as_ref().map(|ask| ask(&[signer_der, intermediate])) {
            None | Some(Revocation::Good) => Ok(()),
            Some(Revocation::Revoked) => Err(Wrong::Revoked.into()),
            Some(Revocation::NoAnswer) => Err(Doubt::Inconclusive("nobody says whether the certificates were taken back".to_owned())),
        }
    }
}

fn time(at: At, body: &[u8]) -> Result<UnixTime, Doubt> {
    let ms = match at {
        At::Now(ms) => ms,
        At::Signed => {
            let claims: Claims = serde_json::from_slice(body).unwrap_or_default();
            claims.signed_date.ok_or(Doubt::Failed(Wrong::Form("it does not say when it was signed")))?
        }
    };
    Ok(UnixTime::since_unix_epoch(Duration::from_millis(ms)))
}

/// The two numbers of an ES256 signature as DER, which is how the certificate's library wants them.
fn as_der(signature: &[u8]) -> Option<Vec<u8>> {
    if signature.len() != 64 {
        return None;
    }
    let integer = |half: &[u8]| {
        let first = half.iter().position(|byte| *byte != 0).unwrap_or(half.len() - 1);
        let digits = &half[first..];
        // A number that begins with a set bit would be read as negative.
        let zero = usize::from(digits[0] & 0x80 != 0);
        let mut der = vec![0x02, u8::try_from(digits.len() + zero).unwrap_or(u8::MAX)];
        der.extend(std::iter::repeat_n(0, zero));
        der.extend_from_slice(digits);
        der
    };
    let numbers = [integer(&signature[..32]), integer(&signature[32..])].concat();
    let mut der = vec![0x30, u8::try_from(numbers.len()).ok()?];
    der.extend(numbers);
    Some(der)
}
