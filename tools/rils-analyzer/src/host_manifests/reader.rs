//! Decode and merge complete manifest fragments within one host context.
use super::*;

pub(super) fn read_manifests(mut paths: Vec<PathBuf>) -> (HostContract, Vec<String>) {
    paths.sort();
    paths.dedup();
    let mut merged: Option<HostContract> = None;
    let mut errors = Vec::new();
    for path in paths {
        let result = (|| -> Result<HostContract, AnyError> {
            let bytes = fs::read(&path).map_err(|error| {
                invalid_data(format!(
                    "failed to read host manifest `{}`: {error}",
                    path.display()
                ))
            })?;
            let contract = HostContract::from_manifest_bytes(&bytes).map_err(|error| {
                invalid_data(format!(
                    "invalid host manifest `{}`: {error}",
                    path.display()
                ))
            })?;
            if contract.host_abi_version() != HOST_CONTRACT_ABI_VERSION {
                return Err(invalid_data(format!(
                    "host manifest `{}` uses ABI {}, but analyzer supports ABI {HOST_CONTRACT_ABI_VERSION}",
                    path.display(),
                    contract.host_abi_version()
                )));
            }
            if let Some(target) = &merged {
                // merge can mutate before failing: publish only a complete fragment.
                let mut candidate = target.clone();
                candidate.merge(&contract).map_err(|error| {
                    invalid_data(format!(
                        "failed to merge host manifest `{}`: {error}",
                        path.display()
                    ))
                })?;
                Ok(candidate)
            } else {
                Ok(contract)
            }
        })();
        match result {
            Ok(contract) => merged = Some(contract),
            Err(error) => errors.push(error.to_string()),
        }
    }
    (merged.unwrap_or_default(), errors)
}
