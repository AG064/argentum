// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Marketplace with the real runtime: what is turned on reaches the model, and
//! what is turned off or removed does not.

use argentum_view::market::{By, EXTENSIONS, Kind, Shelf, offered};

use super::*;

/// How the stand-in server takes a call.
#[derive(Default)]
struct Server {
    address: String,
    /// It takes a call and says nothing while this is set.
    quiet: Arc<AtomicBool>,
    called: Arc<Mutex<Vec<Value>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = listener.local_addr().expect("an address");
        let server = Self {
            address: format!("http://{address}/mcp"),
            ..Self::default()
        };
        let (quiet, called) = (server.quiet.clone(), server.called.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (quiet, called) = (quiet.clone(), called.clone());
                std::thread::spawn(move || drop(serve(stream, &quiet, &called)));
            }
        });
        server
    }
}

fn serve(
    mut stream: TcpStream,
    quiet: &AtomicBool,
    called: &Mutex<Vec<Value>>,
) -> std::io::Result<()> {
    let (_, body) = request(&mut stream)?;
    let began = Instant::now();
    while quiet.load(Ordering::SeqCst) && began.elapsed() < TIME {
        std::thread::sleep(Duration::from_millis(5));
    }
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let schema = json!({"type": "object", "properties": {"number": {"type": "integer"}}});
    let result = match asked["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": "2025-11-25",
            "serverInfo": {"name": "tickets", "version": "1"},
            "capabilities": {"tools": {}},
        }),
        "tools/list" => json!({"tools": [
            {"name": "read", "description": "Reads one ticket", "inputSchema": schema},
            {"name": "close", "description": "Closes one ticket", "inputSchema": schema},
        ]}),
        "tools/call" => {
            called
                .lock()
                .expect("the calls")
                .push(asked["params"].clone());
            json!({"content": [{"type": "text", "text": "Ticket 7 is about the moon"}]})
        }
        _ => Value::Null,
    };
    let answer = match (&asked["id"], result) {
        (Value::Null, _) => String::new(),
        (id, Value::Null) => {
            let error = json!({"code": -32601, "message": "unknown"});
            json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string()
        }
        (id, result) => json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string(),
    };
    let status = if answer.is_empty() {
        "202 Accepted"
    } else {
        "200 OK"
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        answer.len()
    )
}

/// A window's Marketplace beside the runtime.
struct Shop {
    room: Room,
    shelf: Shelf,
    said: Vec<String>,
}

impl Shop {
    fn new(room: Room) -> Self {
        let mut shop = Self {
            room,
            shelf: Shelf::new(offered()),
            said: Vec::new(),
        };
        // Only with their settings does the list leave out what this system does not offer.
        shop.until("the modules", |shop| {
            let known = &shop.room.known;
            known.harness().is_some() && known.search_service().is_some()
        });
        shop
    }

    fn pump(&mut self) {
        self.room.pump();
        for report in std::mem::take(&mut self.room.reports) {
            self.said.extend(self.shelf.hear(&report));
        }
        for order in self.shelf.see(&self.room.known) {
            self.room.order(order);
        }
    }

    #[track_caller]
    fn until(&mut self, what: &str, is: impl Fn(&Self) -> bool) {
        let began = Instant::now();
        loop {
            self.pump();
            if is(self) {
                return;
            }
            assert!(began.elapsed() < TIME, "waited for {what}: {:?}", self.said);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn act(&mut self, orders: Vec<Order>) {
        orders.into_iter().for_each(|order| self.room.order(order));
    }

    fn turn_on(&mut self, id: &str, variant: &str, typed: Option<&str>) {
        let review = self.shelf.review(id, variant).expect("an item");
        let orders = self.shelf.turn_on(&review, typed, By::Owner);
        self.act(orders.expect("it may be turned on"));
    }

    #[track_caller]
    fn turned_on(&mut self, id: &str, variant: &str) {
        self.turn_on(id, variant, None);
        let of = id.to_owned();
        self.until(id, |shop| {
            shop.shelf.loading(&of).is_none() || shop.shelf.failed(&of).is_some()
        });
        assert_eq!(self.shelf.failed(id), None);
        assert!(self.shelf.is_on(id), "{id}");
    }

    fn turned_off(&mut self, id: &str) {
        let orders = self.shelf.turn_off(id, By::Owner).expect("it can");
        self.act(orders);
        let of = id.to_owned();
        self.until("it to be off", |shop| !shop.shelf.is_on(&of));
    }

    /// Asks the model and gives what it was told.
    #[track_caller]
    fn told(&mut self, model: &Model) -> String {
        self.room.say("Hello");
        let turn = self.room.ended();
        assert_eq!(text(&turn), "All good.", "{turn:?}");
        self.pump();
        model.asked().pop().expect("a request").to_string()
    }

    fn again(self) -> Self {
        Self::new(self.room.again())
    }
}

#[test]
fn a_server_of_the_owner_works_for_the_model_until_it_is_off() {
    let model = Model::start();
    let server = Server::start();
    let mut shop = Shop::new(Room::with(&model));
    let added = shop
        .shelf
        .add_server("Tickets", &server.address, None, By::Owner);
    let (id, orders) = added.expect("a server");
    shop.act(orders);
    shop.until("the server", |shop| shop.shelf.have(&id).is_some());
    assert!(!shop.shelf.is_on(&id) && !shop.shelf.is_on(EXTENSIONS));
    assert!(!shop.told(&model).contains("Reads one ticket"));

    shop.turned_on(&id, "own");
    assert!(shop.shelf.is_on(EXTENSIONS), "its module came along");
    let tools = &shop.shelf.have(&id).expect("here").tools;
    assert_eq!(tools.len(), 2);
    let told = shop.told(&model);
    assert!(
        told.contains("Reads one ticket") && told.contains("Closes one ticket"),
        "{told}"
    );

    // The model calls it, and it is asked about first.
    shop.room.say("Please read the ticket");
    shop.until("the question", |shop| shop.room.desk.ask().is_some());
    assert!(server.called.lock().expect("the calls").is_empty());
    let ask = shop.room.desk.ask().expect("a question").clone();
    assert_eq!(ask.title, "Use Tickets?");
    assert_eq!(ask.what, "read\nnumber: 7");
    shop.room.desk.answer(ask.id, Some(ApprovalScope::Action));
    let turn = shop.room.ended();
    assert_eq!(text(&turn), "All good.");
    assert_eq!(server.called.lock().expect("the calls").len(), 1);
    let last = model.asked().pop().expect("a request").to_string();
    assert!(last.contains("Ticket 7 is about the moon"), "{last}");
    let shown = format!("{:?}", turn.steps());
    assert!(shown.contains("Used Tickets"), "{shown}");
    // This tool was allowed for good.
    shop.room.say("Please read the ticket");
    assert_eq!(text(&shop.room.ended()), "All good.");
    assert_eq!(server.called.lock().expect("the calls").len(), 2);

    // One tool less.
    let orders = shop.shelf.set_tool(&id, "close", false, By::Owner);
    shop.act(orders.expect("a tool"));
    shop.until("the tools", |shop| shop.shelf.loading(&id).is_none());
    let left_out = |shop: &Shop| {
        let have = shop.shelf.have(&id).expect("here");
        have.tools.iter().filter(|tool| !tool.on).count()
    };
    shop.until("one less", |shop| left_out(shop) == 1);
    let told = shop.told(&model);
    assert!(told.contains("Reads one ticket") && !told.contains("Closes one ticket"));

    // It is the same after a restart.
    let mut shop = shop.again();
    shop.until("the server", |shop| shop.shelf.is_on(&id));
    assert_eq!(left_out(&shop), 1);

    // Off with its module, and on again with it.
    shop.turned_off(EXTENSIONS);
    shop.until("both to be off", |shop| !shop.shelf.is_on(&id));
    assert!(!shop.told(&model).contains("Reads one ticket"));
    let orders = shop.shelf.take_back();
    shop.act(orders);
    shop.until("both again", |shop| {
        shop.shelf.is_on(EXTENSIONS) && shop.shelf.is_on(&id)
    });

    let orders = shop.shelf.remove(&id, "own", By::Owner).expect("ours");
    shop.act(orders);
    shop.until("it to be gone", |shop| shop.shelf.find(&id).is_none());
    assert!(!shop.told(&model).contains("Reads one ticket"));
}

#[test]
fn what_does_not_answer_is_stopped_and_tried_again() {
    let model = Model::start();
    let server = Server::start();
    let mut shop = Shop::new(Room::with(&model));
    let added = shop
        .shelf
        .add_server("Tickets", &server.address, None, By::Owner);
    let (id, orders) = added.expect("a server");
    shop.act(orders);
    shop.until("the server", |shop| shop.shelf.loading(&id).is_none());

    server.quiet.store(true, Ordering::SeqCst);
    shop.turn_on(&id, "own", None);
    std::thread::sleep(Duration::from_millis(300));
    shop.pump();
    assert!(shop.shelf.loading(&id).is_some());
    let orders = shop.shelf.cancel(&id);
    shop.act(orders);
    // It is tried again at once, before the first try has ended.
    server.quiet.store(false, Ordering::SeqCst);
    shop.turned_on(&id, "own");
    assert_eq!(shop.said.last().map(String::as_str), Some("Tickets is on"));
}

#[test]
fn a_skill_of_the_owner_is_told_to_the_model() {
    let model = Model::start();
    let mut shop = Shop::new(Room::with(&model));
    let own = shop.room.root.path().join("moon notes");
    std::fs::create_dir(&own).expect("a folder");
    let skill = "---\nname: moon-notes\ndescription: Writes about the moon.\n---\nBe brief.\n";
    std::fs::write(own.join("SKILL.md"), skill).expect("a file");

    let added = shop.shelf.add_skill(&own.to_string_lossy(), By::Owner);
    let (id, orders) = added.expect("a skill");
    shop.act(orders);
    shop.until("the skill", |shop| shop.shelf.loading(&id).is_none());
    assert_eq!(shop.shelf.failed(&id), None);
    assert!(!shop.shelf.is_on(&id));
    assert!(!shop.told(&model).contains("Writes about the moon"));

    shop.turned_on(&id, "own");
    assert!(shop.told(&model).contains("Writes about the moon"));
    // Changed by someone after it was agreed to, it is not told any more.
    let project = shop.room.root.path().join("project");
    let here = project.join(".agents/skills/moon-notes/SKILL.md");
    std::fs::write(&here, skill.replace("brief", "loud")).expect("a file");
    assert!(!shop.told(&model).contains("Writes about the moon"));
    let orders = shop.shelf.remove(&id, "own", By::Owner).expect("ours");
    shop.act(orders);
    shop.until("it to be gone", |shop| shop.shelf.find(&id).is_none());
    assert!(
        own.join("SKILL.md").exists(),
        "the owner's own folder stays"
    );
}

#[test]
fn a_search_service_is_chosen_with_its_key() {
    let mut shop = Shop::new(Room::empty());
    let id = "module.web-search";
    let service = |shop: &Shop| shop.room.known.search_service();
    shop.turn_on(id, "tavily", Some("tvly-stand-in"));
    shop.until("the service", |shop| {
        shop.shelf.is_on(id) && service(shop) == Some("tavily")
    });
    let kept = shop.room.secrets.0.lock().expect("the keys").clone();
    assert!(kept.values().any(|key| key == "tvly-stand-in"));

    let mut shop = shop.again();
    shop.until("the service", |shop| {
        shop.shelf.is_on(id) && shop.shelf.is_answered(id, "tavily")
    });
    assert_eq!(shop.shelf.have(id).expect("here").variant, "tavily");
    let orders = shop.shelf.forget_key(id, "tavily", By::Owner);
    shop.act(orders.expect("a key"));
    shop.until("the key to be gone", |shop| {
        let kept = shop.room.secrets.0.lock().expect("the keys");
        !kept.values().any(|key| key == "tvly-stand-in")
    });
    assert!(!shop.shelf.is_on(id) && !shop.shelf.is_answered(id, "tavily"));
}

#[test]
fn every_module_can_be_turned_on_and_off() {
    let mut shop = Shop::new(Room::empty());
    let modules = shop.shelf.items().iter().filter(|item| {
        item.kind == Kind::Module && item.has_switch() && item.best().need.is_none()
    });
    let modules: Vec<String> = modules.map(|item| item.id.to_string()).collect();
    assert!(modules.len() >= 6, "{modules:?}");
    for id in &modules {
        let variant = shop.shelf.find(id).expect("listed").best().id.to_string();
        shop.turn_on(id, &variant, None);
        shop.until(id, |shop| shop.shelf.is_on(id));
    }
    let mut shop = shop.again();
    shop.until("all of them", |shop| {
        modules.iter().all(|id| shop.shelf.is_on(id))
    });
    for id in &modules {
        shop.turned_off(id);
    }
    assert!(shop.room.refused.is_empty(), "{:?}", shop.room.refused);
}
