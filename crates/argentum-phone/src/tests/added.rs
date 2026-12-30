// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What was added is seen at once, on the page that lists it.

use super::*;

impl Rig {
    fn types(&mut self, field: usize, text: &str) {
        self.press("sheet", &field.to_string(), &json!({ "is": text }));
    }

    fn page_id(&self) -> String {
        self.page()["title"].as_str().unwrap_or_default().to_owned()
    }
}

#[test]
fn the_list_of_providers_closes_when_one_was_added() {
    let mut rig = Rig::new();
    rig.go(Place::Models);
    let models = rig.page_id();
    rig.go(Place::AddProvider);
    assert_ne!(rig.page_id(), models);
    rig.press("page", "server", &json!("press"));
    rig.types(0, "http://192.168.1.20:8000/v1");
    rig.types(1, "stand-in-1");
    // The size is missing, so it stays.
    rig.press("sheet", "send", &json!("press"));
    assert!(!rig.part("sheet").is_null());
    assert_ne!(rig.page_id(), models);
    rig.types(2, "32k");
    rig.press("sheet", "send", &json!("press"));
    assert_eq!(rig.page_id(), models);
    assert!(rig.page().to_string().contains("192.168.1.20"));
    assert!(rig.part("toast").to_string().contains("Provider added"));
}
