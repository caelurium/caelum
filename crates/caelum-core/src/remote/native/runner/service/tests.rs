use super::*;
use serde_json::json;
use wiremock::{
    matchers::{basic_auth, method, path},
    Mock, MockServer, ResponseTemplate,
};

#[tokio::test]
async fn runner_readiness_requires_same_process_and_child_session_contract() {
    let server = MockServer::start().await;
    let reg = Registration {
        pid: 123,
        password: "fixture".into(),
        version: VERSION.into(),
        url: server.uri(),
    };
    let port = listener(&reg.url).unwrap().port();
    let client = Client::builder().no_proxy().build().unwrap();
    let get = |p| {
        Mock::given(method("GET"))
            .and(path(p))
            .and(basic_auth("opencode", "fixture"))
    };
    let info = get("/api/info")
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"version":VERSION,"pid":124})),
        )
        .mount_as_scoped(&server)
        .await;
    assert!(verify(&client, port, &reg)
        .await
        .unwrap_err()
        .contains("registration and live service"));
    drop(info);
    get("/api/info")
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"version":VERSION,"pid":123})),
        )
        .mount(&server)
        .await;
    let mut doc = json!({"paths": {
        "/api/session":{"get":{},"post":{"requestBody":{"content":{"application/json":{"schema":{"properties":{
            "id":{},"location":{},"parentID":{},"model":{},"agent":{},"permissions":{}
        }}}}}}}, "/api/session/{sessionID}":{"get":{}}, "/api/session/{sessionID}/message":{"get":{}},
        "/api/session/{sessionID}/prompt":{"post":{}}, "/api/event":{"get":{}},
        "/api/integration":{"get":{}},
        "/api/integration/{integrationID}/connect/oauth":{"post":{}},
        "/api/integration/{integrationID}/connect/oauth/{attemptID}":{"get":{}}
    }});
    let schema = get("/openapi.json")
        .respond_with(ResponseTemplate::new(200).set_body_json(&doc))
        .mount_as_scoped(&server)
        .await;
    assert!(verify(&client, port, &reg)
        .await
        .unwrap_err()
        .contains("lacks the required"));
    drop(schema);
    doc["paths"]["/api/session/{sessionID}/move"] = json!({"post":{}});
    get("/openapi.json")
        .respond_with(ResponseTemplate::new(200).set_body_json(doc))
        .mount(&server)
        .await;
    get("/api/session")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data":[]})))
        .mount(&server)
        .await;
    verify(&client, port, &reg).await.unwrap();
}

#[test]
fn registration_cannot_send_authentication_outside_vm_loopback() {
    for bad in [
        "http://203.0.113.2:3000",
        "http://example.org:80",
        "http://localhost@outside.example:3000",
        "https://localhost:3000",
    ] {
        assert!(listener(bad).is_err());
    }
    assert_eq!(
        listener("http://[::1]:3000").unwrap(),
        "[::1]:3000".parse().unwrap()
    );
}
