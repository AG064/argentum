// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The owner's keys for web search services. They stay in the credential store. One is
//! read for a single search, handed to the search tool and to nothing else, and never
//! reaches the model, an event or the database.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use argentum_domain::modules::{ModuleSettings, SearchService, WEB_SEARCH, WEB_SEARCH_TOOL};
use argentum_platform::SecretStore;
use argentum_security::SecretValue;
use argentum_tools::ToolError;

use super::{RuntimeError, RuntimeService};

pub(crate) type Credentials = Arc<Mutex<Option<Arc<dyn SecretStore>>>>;

const MAX_KEY_BYTES: usize = 512;

fn place(service: SearchService) -> Result<String, RuntimeError> {
    if service.host().is_none() {
        return Err(failed("this search service takes no key"));
    }
    Ok(format!("search/{}", service.id()))
}

/// Where the key of a search service is kept, if it takes one.
pub fn search_key_place(service: SearchService) -> Option<String> {
    place(service).ok()
}

fn failed(what: &str) -> RuntimeError {
    ToolError::Execution(what.to_owned()).into()
}

impl RuntimeService {
    pub fn attach_credential_store(&self, store: Arc<dyn SecretStore>) -> Result<(), RuntimeError> {
        *self
            .credentials
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)? = Some(store);
        Ok(())
    }

    fn credentials(&self) -> Result<Arc<dyn SecretStore>, RuntimeError> {
        self.credentials
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .clone()
            .ok_or_else(|| failed("the credential store is not available"))
    }

    pub fn set_search_key(
        &self,
        service: SearchService,
        key: SecretValue,
    ) -> Result<(), RuntimeError> {
        let place = place(service)?;
        let text = key.expose().trim();
        if text.is_empty()
            || text.len() > MAX_KEY_BYTES
            || !text.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return Err(failed("this is not a key"));
        }
        self.credentials()?
            .set(&place, SecretValue::new(text.to_owned()))
            .map_err(|_| failed("the key could not be saved"))
    }

    pub fn has_search_key(&self, service: SearchService) -> bool {
        let Ok(place) = place(service) else {
            return false;
        };
        self.credentials()
            .is_ok_and(|store| matches!(store.get(&place), Ok(Some(_))))
    }

    /// Says whether there was one.
    pub fn remove_search_key(&self, service: SearchService) -> Result<bool, RuntimeError> {
        let place = place(service)?;
        let store = self.credentials()?;
        let there = matches!(store.get(&place), Ok(Some(_)));
        if there {
            store
                .delete(&place)
                .map_err(|_| failed("the key could not be removed"))?;
        }
        Ok(there)
    }

    /// The key for this one call: only the web search gets one, and only that of the
    /// service the owner chose.
    pub(crate) fn search_key(
        &self,
        tool_id: &str,
        settings: &ModuleSettings,
    ) -> Option<Arc<SecretValue>> {
        if tool_id != WEB_SEARCH_TOOL {
            return None;
        }
        let none = BTreeMap::new();
        let service = SearchService::chosen(settings.get(WEB_SEARCH.id).unwrap_or(&none));
        let store = self.credentials().ok()?;
        store.get(&place(service).ok()?).ok()?.map(Arc::new)
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::modules::SETTING_SEARCH_SERVICE;
    use argentum_platform::PlatformError;

    use super::*;

    #[derive(Default)]
    struct Kept(Mutex<BTreeMap<String, String>>);

    impl SecretStore for Kept {
        fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError> {
            let kept = self.0.lock().unwrap();
            Ok(kept.get(key).cloned().map(SecretValue::new))
        }
        fn set(&self, key: &str, value: SecretValue) -> Result<(), PlatformError> {
            let mut kept = self.0.lock().unwrap();
            kept.insert(key.to_owned(), value.expose().to_owned());
            Ok(())
        }
        fn delete(&self, key: &str) -> Result<(), PlatformError> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_search_key_goes_to_the_search_of_its_own_service_only() {
        let (_root, runtime) = crate::tests::composed_runtime().await;
        let (tavily, brave) = (SearchService::Tavily, SearchService::Brave);
        let key = || SecretValue::new("  synthetic-key-1 ");
        // Without a credential store nothing is saved, and nothing pretends to be.
        assert!(runtime.set_search_key(tavily, key()).is_err());
        assert!(!runtime.has_search_key(tavily));

        let store = Arc::new(Kept::default());
        runtime.attach_credential_store(store).unwrap();
        for bad in ["", "   ", "two words", "line\nbreak"] {
            assert!(runtime
                .set_search_key(tavily, SecretValue::new(bad))
                .is_err());
        }
        assert!(runtime
            .set_search_key(SearchService::Searxng, key())
            .is_err());
        runtime.set_search_key(tavily, key()).unwrap();
        assert!(runtime.has_search_key(tavily) && !runtime.has_search_key(brave));

        let settings = |service: SearchService| -> ModuleSettings {
            let chosen =
                BTreeMap::from([(SETTING_SEARCH_SERVICE.to_owned(), service.id().to_owned())]);
            BTreeMap::from([(WEB_SEARCH.id.to_owned(), chosen)])
        };
        let handed = |tool: &str, service| {
            let key = runtime.search_key(tool, &settings(service))?;
            Some(key.expose().to_owned())
        };
        assert_eq!(
            handed("web_search", tavily).as_deref(),
            Some("synthetic-key-1")
        );
        for (tool, service) in [
            ("web_search", brave),
            ("web_search", SearchService::Searxng),
            ("web_fetch", tavily),
            ("execute_shell", tavily),
        ] {
            assert_eq!(handed(tool, service), None, "{tool}");
        }
        assert!(runtime.remove_search_key(tavily).unwrap());
        assert!(!runtime.remove_search_key(tavily).unwrap());
        assert_eq!(handed("web_search", tavily), None);
    }
}
