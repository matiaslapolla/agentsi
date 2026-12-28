//! The files that hold a password or a key by their name. The composer does not offer them and
//! does not attach them.

/// Names that hold secrets.
const NAMES: [&str; 22] = [
    ".env",
    ".envrc",
    ".netrc",
    "_netrc",
    ".npmrc",
    ".pypirc",
    ".pgpass",
    ".my.cnf",
    ".htpasswd",
    ".git-credentials",
    ".dockercfg",
    ".vault-token",
    ".vault_pass",
    "kubeconfig",
    "credentials",
    "credentials.json",
    "credentials.toml",
    "client_secret.json",
    "service-account.json",
    "service_account.json",
    "master.key",
    "auth.json",
];
/// The ends of names that hold keys.
const ENDS: [&str; 12] = [
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    ".p8",
    ".jks",
    ".keystore",
    ".kdbx",
    ".ppk",
    ".gpg",
    ".asc",
    ".tfvars",
];
/// The names of SSH keys. The `.pub` file is public.
const KEYS: [&str; 5] = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "id_xmss"];
/// Folders whose files are secrets.
const FOLDERS: [&str; 6] = [".ssh", ".aws", ".gnupg", ".azure", ".kube", ".docker"];
/// The parts of a name that say that the file is only an example.
const EXAMPLES: [&str; 5] = ["example", "sample", "template", "dist", "defaults"];

/// True for the path of a file that holds secrets by its name.
pub fn is_secret(path: &str) -> bool {
    let path = path.to_lowercase();
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or_default();
    if parts.any(|p| FOLDERS.contains(&p)) {
        return true;
    }
    if name.split('.').any(|p| EXAMPLES.contains(&p)) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or_default();
    NAMES.contains(&name)
        || KEYS.contains(&name)
        || ENDS.iter().any(|e| name.ends_with(e))
        || name.starts_with(".env.")
        || name.ends_with(".env")
        // `secrets.yml` holds secrets, and `secrets.rs` is code that reads them.
        || (matches!(stem, "secret" | "secrets")
            && [".yml", ".yaml", ".json", ".toml", ".txt", ".ini"]
                .iter()
                .any(|e| name.ends_with(e)))
}

#[cfg(test)]
mod tests {
    use super::is_secret;

    #[test]
    fn a_secret_file_is_known_by_its_name_and_code_is_not_one() {
        for secret in [
            ".env",
            "app/.env.production",
            "prod.env",
            ".ENV",
            "certs/server.pem",
            "id_ed25519",
            ".ssh/config",
            "a/.aws/config",
            "config/secrets.yml",
            "infra/prod.tfvars",
            ".npmrc",
        ] {
            assert!(is_secret(secret), "{secret}");
        }
        for open in [
            ".env.example",
            "src/secret.rs",
            "src/env.rs",
            "id_ed25519.pub",
            "docs/keys.md",
            "monkey.rs",
            "environment.ts",
            "credentials.rs",
            "terraform.tfvars.example",
        ] {
            assert!(!is_secret(open), "{open}");
        }
    }
}
