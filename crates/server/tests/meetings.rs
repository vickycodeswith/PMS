/// End-to-end integration tests for Meeting Management, HR availability,
/// room conflict prevention, notifications, structured MoM, attachments,
/// post-meeting tagging, contributions, permissions, sorting, and org isolation.
mod common;

use common::*;
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn meeting_lifecycle_availability_mom_tagging_contributions_and_org_isolation() {
    let app = spawn().await;
    let owner = app.setup(false).await;
    let (alice, alice_id) = app.user(&owner, "Alice Engineer", "alice@acme.test", "member").await;
    let (bob, bob_id) = app.user(&owner, "Bob Designer", "bob@acme.test", "member").await;
    let (_carol, carol_id) = app.user(&owner, "Carol Leave", "carol@acme.test", "member").await;
    let (guest, _) = app.user(&owner, "Gary Guest", "gary@acme.test", "guest").await;

    // 1. Create two organizations for data separation checks
    let org_a = post(&owner, app.url("/organizations"), json!({"name": "Alpha Corp"})).await;
    let org_a_id = org_a["id"].as_str().unwrap().to_string();
    let org_b = post(&owner, app.url("/organizations"), json!({"name": "Beta Ltd"})).await;
    let org_b_id = org_b["id"].as_str().unwrap().to_string();

    // 2. Populate HR/employee profiles (including one employee on leave)
    let (s, _) = send(
        &owner,
        Method::PUT,
        app.url(&format!("/employees/{alice_id}")),
        json!({"employeeNumber": "EMP-01", "department": "Engineering", "designation": "Senior Dev", "employmentStatus": "active"}),
    )
    .await;
    assert_eq!(s, 204);
    let (s, _) = send(
        &owner,
        Method::PUT,
        app.url(&format!("/employees/{carol_id}")),
        json!({"employeeNumber": "EMP-03", "department": "Operations", "designation": "Coordinator", "employmentStatus": "on_leave"}),
    )
    .await;
    assert_eq!(s, 204);

    // 3. Create meeting for Alpha Corp in Room 204 with Alice
    let (s, m1) = send(
        &owner,
        Method::POST,
        app.url("/meetings"),
        json!({
            "title": "Alpha Kickoff",
            "meetingType": "company",
            "organizationId": org_a_id,
            "date": "2026-06-10",
            "startTime": "10:00",
            "endTime": "11:00",
            "roomNumber": "204",
            "description": "Kickoff agenda",
            "participantIds": [alice_id],
        }),
    )
    .await;
    assert_eq!(s, 201, "create m1 failed: {m1}");
    let m1_id = m1["id"].as_str().unwrap().to_string();
    assert_eq!(m1["organization"]["name"], "Alpha Corp");
    assert_eq!(m1["roomNumber"], "204");

    // 4. Verify availability API returns HR metadata, flags Alice busy, Carol on leave, and Room 204 booked
    let avail = get(&owner, app.url("/meetings/availability?date=2026-06-10&startTime=10:30&endTime=11:30")).await;
    let emps = avail["employees"].as_array().unwrap();
    let alice_av = emps.iter().find(|e| e["id"] == alice_id.as_str()).unwrap();
    assert_eq!(alice_av["available"], false);
    assert_eq!(alice_av["department"], "Engineering");
    assert_eq!(alice_av["employeeNumber"], "EMP-01");
    assert!(alice_av["reason"].as_str().unwrap().contains("Alpha Kickoff"), "{alice_av}");
    let carol_av = emps.iter().find(|e| e["id"] == carol_id.as_str()).unwrap();
    assert_eq!(carol_av["available"], false);
    assert!(carol_av["reason"].as_str().unwrap().contains("On leave"), "{carol_av}");
    let bob_av = emps.iter().find(|e| e["id"] == bob_id.as_str()).unwrap();
    assert_eq!(bob_av["available"], true);
    let booked = avail["bookedRooms"].as_array().unwrap();
    assert!(booked.iter().any(|r| r["roomNumber"] == "204" && r["title"] == "Alpha Kickoff"), "{booked:?}");

    // 5. Backend blocks room double-booking (409)
    let (s, err) = send(
        &owner,
        Method::POST,
        app.url("/meetings"),
        json!({
            "title": "Room Conflict Meeting",
            "meetingType": "company",
            "organizationId": org_b_id,
            "date": "2026-06-10",
            "startTime": "10:30",
            "endTime": "11:30",
            "roomNumber": "204",
            "participantIds": [bob_id],
        }),
    )
    .await;
    assert_eq!(s, 409, "room double-booking must be rejected: {err}");

    // 6. Backend blocks overlapping participant assignment (409)
    let (s, err) = send(
        &owner,
        Method::POST,
        app.url("/meetings"),
        json!({
            "title": "Participant Conflict Meeting",
            "meetingType": "company",
            "organizationId": org_b_id,
            "date": "2026-06-10",
            "startTime": "10:30",
            "endTime": "11:30",
            "roomNumber": "305",
            "participantIds": [alice_id],
        }),
    )
    .await;
    assert_eq!(s, 409, "participant overlap must be rejected: {err}");

    // 7. Create a second later meeting for Beta Ltd in Room 305 with Bob
    let (s, m2) = send(
        &owner,
        Method::POST,
        app.url("/meetings"),
        json!({
            "title": "Beta Planning",
            "meetingType": "company",
            "organizationId": org_b_id,
            "date": "2026-06-12",
            "startTime": "14:00",
            "endTime": "15:00",
            "roomNumber": "305",
            "participantIds": [bob_id],
        }),
    )
    .await;
    assert_eq!(s, 201, "{m2}");
    let m2_id = m2["id"].as_str().unwrap().to_string();

    // 8. Verify notifications were sent to Alice on creation and updated on room change
    let alice_notifs = get(&alice, app.url("/notifications")).await;
    let items = alice_notifs["items"].as_array().unwrap();
    assert!(items.iter().any(|n| n["kind"] == "meeting_invited" && n["data"]["meetingId"] == m1_id.as_str() && n["data"]["roomNumber"] == "204"), "{items:?}");
    let (s, _) = send(&owner, Method::PATCH, app.url(&format!("/meetings/{m1_id}")), json!({"roomNumber": "208"})).await;
    assert_eq!(s, 200);
    let alice_notifs2 = get(&alice, app.url("/notifications")).await;
    assert!(alice_notifs2["items"].as_array().unwrap().iter().any(|n| n["kind"] == "meeting_updated" && n["data"]["roomNumber"] == "208"), "{alice_notifs2}");

    // 9. Verify sorting (latest first default, oldest first explicit) and organization isolation
    let latest = get(&owner, app.url("/meetings")).await;
    let arr = latest.as_array().unwrap();
    assert_eq!(arr[0]["id"], m2_id.as_str(), "latest meeting must appear first");
    assert_eq!(arr[1]["id"], m1_id.as_str());
    let oldest = get(&owner, app.url("/meetings?sort=oldest")).await;
    let arr_old = oldest.as_array().unwrap();
    assert_eq!(arr_old[0]["id"], m1_id.as_str(), "oldest meeting must appear first");
    let only_a = get(&owner, app.url(&format!("/meetings?organization={org_a_id}"))).await;
    assert_eq!(only_a.as_array().unwrap().len(), 1);
    assert_eq!(only_a[0]["id"], m1_id.as_str());
    let only_b = get(&owner, app.url(&format!("/meetings?organization={org_b_id}"))).await;
    assert_eq!(only_b.as_array().unwrap().len(), 1);
    assert_eq!(only_b[0]["id"], m2_id.as_str());

    // 10. Reject invalid recording URLs and unauthorized MoM saves
    let (s, _) = send(
        &owner,
        Method::PUT,
        app.url(&format!("/meetings/{m1_id}/mom")),
        json!({"recordingUrl": "javascript:alert(1)", "points": [{"text": "Point 1", "memberIds": [alice_id]}]}),
    )
    .await;
    assert_eq!(s, 400);
    let (s, _) =
        send(&alice, Method::PUT, app.url(&format!("/meetings/{m1_id}/mom")), json!({"points": [{"text": "Unauthorized overwrite", "memberIds": []}]})).await;
    assert_eq!(s, 403, "member cannot overwrite organizer's main MoM");

    // 11. Organizer saves structured MoM with ordered points, multiple members, notes, recording link
    let (s, saved) = send(
        &owner,
        Method::PUT,
        app.url(&format!("/meetings/{m1_id}/mom")),
        json!({
            "notes": "Follow up next Monday.",
            "recordingUrl": "https://meet.example.com/recordings/alpha-kickoff",
            "points": [
                {"text": "Finalize architecture", "memberIds": [alice_id, bob_id]},
                {"text": "Confirm timeline", "memberIds": [alice_id]},
            ],
        }),
    )
    .await;
    assert_eq!(s, 200, "save mom failed: {saved}");
    assert_eq!(saved["momNotes"], "Follow up next Monday.");
    assert_eq!(saved["recordingUrl"], "https://meet.example.com/recordings/alpha-kickoff");
    assert_eq!(saved["discussions"].as_array().unwrap().len(), 2);
    assert_eq!(saved["discussions"][0]["details"], "Finalize architecture");
    assert_eq!(saved["discussions"][0]["members"].as_array().unwrap().len(), 2);
    assert_eq!(saved["discussions"][1]["details"], "Confirm timeline");
    let first_disc_id = saved["discussions"][0]["id"].as_str().unwrap().to_string();

    // 12. Verify hasMom filter works
    let with_mom = get(&owner, app.url("/meetings?hasMom=true")).await;
    assert_eq!(with_mom.as_array().unwrap().len(), 1);
    assert_eq!(with_mom[0]["id"], m1_id.as_str());

    // 13. Upload and download a meeting attachment
    let part = reqwest::multipart::Part::bytes(b"Meeting notes PDF content".to_vec()).file_name("agenda.txt").mime_str("text/plain").unwrap();
    let form = reqwest::multipart::Form::new().part("file", part);
    let upload_resp = owner.post(app.url(&format!("/meetings/{m1_id}/attachments"))).multipart(form).send().await.unwrap();
    assert_eq!(upload_resp.status(), 201);
    let uploaded_json: Value = upload_resp.json().await.unwrap();
    let att_id = uploaded_json[0]["id"].as_str().unwrap();
    let dl = owner.get(app.url(&format!("/meeting-attachments/{att_id}"))).send().await.unwrap();
    assert_eq!(dl.status(), 200);
    assert_eq!(dl.bytes().await.unwrap().as_ref(), b"Meeting notes PDF content");

    // 14. Tag Bob after the meeting (associated with discussion point 1); Alice's original attendance stays intact
    let (s, _) = send(&owner, Method::PATCH, app.url(&format!("/meetings/{m1_id}/participants/{alice_id}")), json!({"attendance": "attended"})).await;
    assert_eq!(s, 204);
    let (s, tagged) =
        send(&owner, Method::POST, app.url(&format!("/meetings/{m1_id}/mom/members")), json!({"userIds": [bob_id, alice_id], "discussionId": first_disc_id}))
            .await;
    assert_eq!(s, 200, "{tagged}");
    let ps = tagged["participants"].as_array().unwrap();
    let alice_p = ps.iter().find(|p| p["userId"] == alice_id.as_str()).unwrap();
    assert_eq!(alice_p["attendance"], "attended", "existing attendance must never be altered by tagging");
    assert_eq!(alice_p["addedAfterMeeting"], false);
    let bob_p = ps.iter().find(|p| p["userId"] == bob_id.as_str()).unwrap();
    assert_eq!(bob_p["addedAfterMeeting"], true);
    let bob_notifs = get(&bob, app.url("/notifications")).await;
    assert!(bob_notifs["items"].as_array().unwrap().iter().any(|n| n["kind"] == "meeting_tagged" && n["data"]["meetingId"] == m1_id.as_str()), "{bob_notifs}");

    // 15. Post-meeting contributions: Alice posts, Bob cannot edit/delete Alice's, Alice can edit hers
    let (s, contrib) = send(
        &alice,
        Method::POST,
        app.url(&format!("/meetings/{m1_id}/contributions")),
        json!({"discussionId": first_disc_id, "content": "Added benchmark numbers after the call."}),
    )
    .await;
    assert_eq!(s, 201, "{contrib}");
    let cid = contrib["id"].as_str().unwrap().to_string();

    let (s, _) = send(&bob, Method::PATCH, app.url(&format!("/meetings/{m1_id}/contributions/{cid}")), json!({"content": "Tamper"})).await;
    assert_eq!(s, 403, "other participants cannot edit someone else's contribution");
    let (s, _) = send(&bob, Method::DELETE, app.url(&format!("/meetings/{m1_id}/contributions/{cid}")), Value::Null).await;
    assert_eq!(s, 403, "other participants cannot delete someone else's contribution");
    let (s, _) =
        send(&alice, Method::PATCH, app.url(&format!("/meetings/{m1_id}/contributions/{cid}")), json!({"content": "Updated benchmark numbers."})).await;
    assert_eq!(s, 204);

    // 16. Verify original organizer MoM content intact + contribution present + Markdown export
    let detail = get(&alice, app.url(&format!("/meetings/{m1_id}"))).await;
    assert_eq!(detail["discussions"][0]["details"], "Finalize architecture");
    assert_eq!(detail["contributions"][0]["content"], "Updated benchmark numbers.");
    let md = alice.get(app.url(&format!("/meetings/{m1_id}/minutes.md"))).send().await.unwrap().text().await.unwrap();
    assert!(
        md.contains("Minutes of Meeting (MoM)")
            && md.contains("Alpha Corp")
            && md.contains("Finalize architecture")
            && md.contains("Updated benchmark numbers."),
        "{md}"
    );

    // 17. Uninvited guest cannot view the meeting (404 avoids leaking meeting existence)
    let (s, _) = send(&guest, Method::GET, app.url(&format!("/meetings/{m1_id}")), Value::Null).await;
    assert_eq!(s, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn collaborative_mom_notes_permissions_and_persistence() {
    let app = spawn().await;
    let owner = app.setup(false).await;
    let (admin, _) = app.user(&owner, "Ada Admin", "ada@acme.test", "admin").await;
    let (alice, alice_id) = app.user(&owner, "Alice Member", "alice@acme.test", "member").await;
    let (bob, _bob_id) = app.user(&owner, "Bob Bystander", "bob@acme.test", "member").await;
    let (guest, guest_id) = app.user(&owner, "Gary Guest", "gary@acme.test", "guest").await;

    // 1. Company meeting with Alice and Gary (Guest) invited; Bob is an active Member not in participants.
    let (s, m) = send(
        &owner,
        Method::POST,
        app.url("/meetings"),
        json!({
            "title": "All-Hands Sync",
            "meetingType": "company",
            "date": "2026-07-01",
            "startTime": "09:00",
            "endTime": "10:00",
            "participantIds": [alice_id, guest_id],
        }),
    )
    .await;
    assert_eq!(s, 201, "{m}");
    let mid = m["id"].as_str().unwrap();

    // Check reported permissions per role
    assert_eq!(get(&owner, app.url(&format!("/meetings/{mid}"))).await["permissions"]["canContribute"], true);
    assert_eq!(get(&admin, app.url(&format!("/meetings/{mid}"))).await["permissions"]["canContribute"], true);
    assert_eq!(get(&alice, app.url(&format!("/meetings/{mid}"))).await["permissions"]["canContribute"], true);
    assert_eq!(get(&bob, app.url(&format!("/meetings/{mid}"))).await["permissions"]["canContribute"], true);
    assert_eq!(get(&guest, app.url(&format!("/meetings/{mid}"))).await["permissions"]["canContribute"], false);

    // 2. Owner, Admin, participating Member (Alice), and non-participating Member with access (Bob) all add notes.
    let (s, c_owner) = send(&owner, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Owner summary note."})).await;
    assert_eq!(s, 201, "{c_owner}");
    let owner_cid = c_owner["id"].as_str().unwrap();

    let (s, c_admin) = send(&admin, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Admin follow-up note."})).await;
    assert_eq!(s, 201, "{c_admin}");
    let admin_cid = c_admin["id"].as_str().unwrap();

    let (s, c_alice) = send(&alice, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Alice action note."})).await;
    assert_eq!(s, 201, "{c_alice}");
    let alice_cid = c_alice["id"].as_str().unwrap();

    let (s, c_bob) = send(&bob, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Bob feedback note."})).await;
    assert_eq!(s, 201, "{c_bob}");
    let bob_cid = c_bob["id"].as_str().unwrap();

    // 3. Guest (even though invited as participant) cannot add, edit, or delete notes.
    let (s, _) = send(&guest, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Guest note"})).await;
    assert_eq!(s, 403, "guest must not add MoM notes");
    let (s, _) = send(&guest, Method::PATCH, app.url(&format!("/meetings/{mid}/contributions/{alice_cid}")), json!({"content": "Guest edit"})).await;
    assert_eq!(s, 403, "guest must not edit MoM notes");
    let (s, _) = send(&guest, Method::DELETE, app.url(&format!("/meetings/{mid}/contributions/{alice_cid}")), Value::Null).await;
    assert_eq!(s, 403, "guest must not delete MoM notes");

    // 4. Members can edit their own notes, cannot overwrite organizer's main MoM or other members' notes.
    let (s, _) = send(&alice, Method::PATCH, app.url(&format!("/meetings/{mid}/contributions/{alice_cid}")), json!({"content": "Alice updated note."})).await;
    assert_eq!(s, 204);
    let (s, _) = send(&alice, Method::PATCH, app.url(&format!("/meetings/{mid}/contributions/{bob_cid}")), json!({"content": "Hijack"})).await;
    assert_eq!(s, 403);
    let (s, _) = send(&alice, Method::DELETE, app.url(&format!("/meetings/{mid}/contributions/{owner_cid}")), Value::Null).await;
    assert_eq!(s, 403);
    let (s, _) =
        send(&alice, Method::PUT, app.url(&format!("/meetings/{mid}/mom")), json!({"notes": "Overwrite", "points": [{"text": "P1", "memberIds": []}]})).await;
    assert_eq!(s, 403);

    // 5. Strict author-only edit/delete: Admin and Owner cannot edit or delete another member's contribution by default.
    let (s, _) = send(&admin, Method::PATCH, app.url(&format!("/meetings/{mid}/contributions/{admin_cid}")), json!({"content": "Admin edited note."})).await;
    assert_eq!(s, 204);
    let (s, _) = send(&admin, Method::PATCH, app.url(&format!("/meetings/{mid}/contributions/{bob_cid}")), json!({"content": "Admin hijack"})).await;
    assert_eq!(s, 403, "admin must not edit another user's contribution");
    let (s, _) = send(&admin, Method::DELETE, app.url(&format!("/meetings/{mid}/contributions/{bob_cid}")), Value::Null).await;
    assert_eq!(s, 403, "admin must not delete another user's contribution");
    let (s, _) = send(&owner, Method::PATCH, app.url(&format!("/meetings/{mid}/contributions/{bob_cid}")), json!({"content": "Owner hijack"})).await;
    assert_eq!(s, 403, "owner must not edit another user's contribution");
    let (s, _) = send(&owner, Method::DELETE, app.url(&format!("/meetings/{mid}/contributions/{bob_cid}")), Value::Null).await;
    assert_eq!(s, 403, "owner must not delete another user's contribution");

    // Verify canEdit flag reflects strict author-only permissions for Admin.
    let admin_view = get(&admin, app.url(&format!("/meetings/{mid}"))).await;
    let admin_contribs = admin_view["contributions"].as_array().unwrap();
    assert_eq!(admin_contribs.iter().find(|c| c["id"] == admin_cid).unwrap()["canEdit"], true);
    assert_eq!(admin_contribs.iter().find(|c| c["id"] == bob_cid).unwrap()["canEdit"], false);

    // Author can delete their own contribution.
    let (s, c_temp) = send(&bob, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Temp note."})).await;
    assert_eq!(s, 201);
    let temp_cid = c_temp["id"].as_str().unwrap();
    let (s, _) = send(&bob, Method::DELETE, app.url(&format!("/meetings/{mid}/contributions/{temp_cid}")), Value::Null).await;
    assert_eq!(s, 204);

    // 6. Concurrent contributions from multiple users persist without data loss.
    let (r1, r2, r3, r4) = tokio::join!(
        send(&owner, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Concurrent owner note."})),
        send(&admin, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Concurrent admin note."})),
        send(&alice, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Concurrent alice note."})),
        send(&bob, Method::POST, app.url(&format!("/meetings/{mid}/contributions")), json!({"content": "Concurrent bob note."})),
    );
    assert_eq!(r1.0, 201);
    assert_eq!(r2.0, 201);
    assert_eq!(r3.0, 201);
    assert_eq!(r4.0, 201);

    // 7. All contributions persist together without overwriting each other and appear in Markdown export.
    let detail = get(&bob, app.url(&format!("/meetings/{mid}"))).await;
    let notes: Vec<&str> = detail["contributions"].as_array().unwrap().iter().filter_map(|c| c["content"].as_str()).collect();
    assert_eq!(notes.len(), 8, "{notes:?}");
    for expected in [
        "Owner summary note.",
        "Admin edited note.",
        "Alice updated note.",
        "Bob feedback note.",
        "Concurrent owner note.",
        "Concurrent admin note.",
        "Concurrent alice note.",
        "Concurrent bob note.",
    ] {
        assert!(notes.contains(&expected), "missing contribution: {expected}");
    }

    let md = alice.get(app.url(&format!("/meetings/{mid}/minutes.md"))).send().await.unwrap().text().await.unwrap();
    assert!(
        md.contains("Owner summary note.")
            && md.contains("Admin edited note.")
            && md.contains("Alice updated note.")
            && md.contains("Bob feedback note.")
            && md.contains("Concurrent bob note.")
    );

    // 8. Legacy mom_notes is preserved when PUT /meetings/{id}/mom omits `notes`.
    let (s, saved) = send(
        &owner,
        Method::PUT,
        app.url(&format!("/meetings/{mid}/mom")),
        json!({"notes": "Legacy summary preserved.", "points": [{"text": "Initial point", "memberIds": []}]}),
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(saved["momNotes"], "Legacy summary preserved.");
    let (s, saved2) =
        send(&owner, Method::PUT, app.url(&format!("/meetings/{mid}/mom")), json!({"points": [{"text": "Updated point", "memberIds": []}]})).await;
    assert_eq!(s, 200);
    assert_eq!(saved2["momNotes"], "Legacy summary preserved.");

    // 9. Project meeting visibility: member without access to a private project gets 404 on GET and POST notes.
    let proj = post(&owner, app.url("/projects"), json!({"name": "Secret Proj", "key": "SEC"})).await;
    let proj_id = proj["id"].as_str().unwrap();
    let (s, _) = send(&owner, Method::PATCH, app.url("/projects/SEC"), json!({"defaultRole": "none"})).await;
    assert_eq!(s, 200);
    let (s, pm) = send(
        &owner,
        Method::POST,
        app.url("/meetings"),
        json!({
            "title": "Secret Review",
            "meetingType": "project",
            "projectId": proj_id,
            "date": "2026-07-02",
            "startTime": "11:00",
            "endTime": "12:00",
            "participantIds": [],
        }),
    )
    .await;
    assert_eq!(s, 201, "{pm}");
    let pmid = pm["id"].as_str().unwrap();
    assert_eq!(send(&bob, Method::GET, app.url(&format!("/meetings/{pmid}")), Value::Null).await.0, 404);
    assert_eq!(send(&bob, Method::POST, app.url(&format!("/meetings/{pmid}/contributions")), json!({"content": "Sneak"})).await.0, 404);

    // Grant Alice Viewer access to the private project -> she can view and add a note without being in participantIds.
    let (s, _) = send(&owner, Method::PUT, app.url("/projects/SEC/members"), json!([{"subjectType": "user", "subjectId": alice_id, "role": "viewer"}])).await;
    assert_eq!(s, 204, "unexpected status adding viewer: {s}");
    assert_eq!(get(&alice, app.url(&format!("/meetings/{pmid}"))).await["permissions"]["canContribute"], true);
    let (s, _) = send(&alice, Method::POST, app.url(&format!("/meetings/{pmid}/contributions")), json!({"content": "Viewer member note."})).await;
    assert_eq!(s, 201);
}

#[tokio::test(flavor = "multi_thread")]
async fn migration_0052_backfills_legacy_mom_notes_safely_and_idempotently() {
    let app = spawn().await;
    let owner = app.setup(false).await;
    let (_, alice_id) = app.user(&owner, "Alice Legacy", "alice-leg@acme.test", "member").await;
    let (_, bob_id) = app.user(&owner, "Bob Organizer", "bob-leg@acme.test", "member").await;
    let owner_id = get(&owner, app.url("/me")).await["user"]["id"].as_str().unwrap().to_string();

    let migration_sql = include_str!("../migrations/0052_migrate_mom_notes_to_contributions.sql");

    let mk = |title: &str, date: &str| {
        json!({
            "title": title,
            "meetingType": "company",
            "date": date,
            "startTime": "10:00",
            "endTime": "11:00",
            "participantIds": [],
        })
    };

    // A: mom_saved_by exists -> attributed to Alice
    let m_a = post(&owner, app.url("/meetings"), mk("Legacy A", "2026-08-01")).await["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE meetings SET mom_notes = '  Note from Alice.  ', mom_saved_by = $2::uuid, mom_saved_at = '2026-08-01T11:30:00Z' WHERE id = $1::uuid")
        .bind(&m_a)
        .bind(&alice_id)
        .execute(&app.state.db)
        .await
        .unwrap();

    // B: mom_saved_by is NULL (deleted user ON DELETE SET NULL) -> falls back to organizer (Bob)
    let m_b = post(&owner, app.url("/meetings"), mk("Legacy B", "2026-08-02")).await["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE meetings SET mom_notes = 'Note falling back to organizer.', mom_saved_by = NULL, organizer_id = $2::uuid WHERE id = $1::uuid")
        .bind(&m_b)
        .bind(&bob_id)
        .execute(&app.state.db)
        .await
        .unwrap();

    // C: mom_saved_by and organizer_id are NULL -> falls back to created_by (owner)
    let m_c = post(&owner, app.url("/meetings"), mk("Legacy C", "2026-08-03")).await["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE meetings SET mom_notes = 'Note falling back to creator.', mom_saved_by = NULL, organizer_id = NULL WHERE id = $1::uuid")
        .bind(&m_c)
        .execute(&app.state.db)
        .await
        .unwrap();

    // D: all three author columns NULL -> skipped cleanly without failing migration, mom_notes kept
    let m_d = post(&owner, app.url("/meetings"), mk("Legacy D", "2026-08-04")).await["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE meetings SET mom_notes = 'Unattributed legacy note.', mom_saved_by = NULL, organizer_id = NULL, created_by = NULL WHERE id = $1::uuid")
        .bind(&m_d)
        .execute(&app.state.db)
        .await
        .unwrap();

    // E: same author already has a matching contribution -> must not duplicate
    let m_e = post(&owner, app.url("/meetings"), mk("Legacy E", "2026-08-05")).await["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE meetings SET mom_notes = 'Already migrated.', mom_saved_by = $2::uuid WHERE id = $1::uuid")
        .bind(&m_e)
        .bind(&owner_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (s, _) = send(&owner, Method::POST, app.url(&format!("/meetings/{m_e}/contributions")), json!({"content": "Already migrated."})).await;
    assert_eq!(s, 201);

    // F: a different user independently contributed identical text -> must NOT skip Alice's legacy note
    let m_f = post(&owner, app.url("/meetings"), mk("Legacy F", "2026-08-06")).await["id"].as_str().unwrap().to_string();
    sqlx::query("UPDATE meetings SET mom_notes = 'Same text.', mom_saved_by = $2::uuid WHERE id = $1::uuid")
        .bind(&m_f)
        .bind(&alice_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (s, _) = send(&owner, Method::POST, app.url(&format!("/meetings/{m_f}/contributions")), json!({"content": "Same text."})).await;
    assert_eq!(s, 201);

    // Run migration SQL twice to confirm idempotency
    sqlx::raw_sql(migration_sql).execute(&app.state.db).await.unwrap();
    sqlx::raw_sql(migration_sql).execute(&app.state.db).await.unwrap();

    let all_ids = vec![
        uuid::Uuid::parse_str(&m_a).unwrap(),
        uuid::Uuid::parse_str(&m_b).unwrap(),
        uuid::Uuid::parse_str(&m_c).unwrap(),
        uuid::Uuid::parse_str(&m_d).unwrap(),
        uuid::Uuid::parse_str(&m_e).unwrap(),
        uuid::Uuid::parse_str(&m_f).unwrap(),
    ];

    let rows: Vec<(String, Option<uuid::Uuid>, String)> = sqlx::query_as(
        "SELECT meeting_id::text, discussion_id, author_id::text || '|' || content
           FROM meeting_contributions
          WHERE meeting_id = ANY($1::uuid[])
          ORDER BY meeting_id, author_id",
    )
    .bind(&all_ids)
    .fetch_all(&app.state.db)
    .await
    .unwrap();

    assert_eq!(rows.len(), 6, "expected A, B, C, single E, and both Owner+Alice on F (D skipped): {rows:?}");
    let find = |mid: &str| rows.iter().find(|r| r.0 == mid).unwrap();
    assert_eq!(find(&m_a).1, None, "discussion_id must be nullable/NULL");
    assert_eq!(find(&m_a).2, format!("{alice_id}|Note from Alice."));
    assert_eq!(find(&m_b).2, format!("{bob_id}|Note falling back to organizer."));
    assert_eq!(find(&m_c).2, format!("{owner_id}|Note falling back to creator."));
    assert!(rows.iter().all(|r| r.0 != m_d));
    assert_eq!(rows.iter().filter(|r| r.0 == m_e).count(), 1, "same-author matching contribution must not duplicate");
    let f_rows: Vec<&str> = rows.iter().filter(|r| r.0 == m_f).map(|r| r.2.as_str()).collect();
    assert_eq!(f_rows.len(), 2, "different author's identical text must not skip legacy note: {f_rows:?}");
    assert!(f_rows.contains(&format!("{owner_id}|Same text.").as_str()));
    assert!(f_rows.contains(&format!("{alice_id}|Same text.").as_str()));

    // Verify original meetings.mom_notes values remain untouched
    let preserved: i64 = sqlx::query_scalar("SELECT count(*) FROM meetings WHERE id = ANY($1::uuid[]) AND mom_notes IS NOT NULL")
        .bind(&all_ids)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(preserved, 6);

    // Verify LATERAL fallback handles even a non-existent/deleted mom_saved_by UUID (e.g. from a restore)
    let fallback_id: uuid::Uuid = sqlx::query_scalar(
        "SELECT author.id
           FROM meetings m
           CROSS JOIN LATERAL (
               SELECT u.id
               FROM (VALUES (1, '00000000-0000-0000-0000-00000000dead'::uuid), (2, m.organizer_id), (3, m.created_by)) AS c(ord, user_id)
               JOIN users u ON u.id = c.user_id AND u.workspace_id = m.workspace_id
               ORDER BY c.ord
               LIMIT 1
           ) AS author
          WHERE m.id = $1::uuid",
    )
    .bind(uuid::Uuid::parse_str(&m_b).unwrap())
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(fallback_id.to_string(), bob_id);
}

#[tokio::test(flavor = "multi_thread")]
async fn collaborative_recording_links_attachments_and_migration_0053() {
    let app = spawn().await;
    let owner = app.setup(false).await;
    let (admin, _) = app.user(&owner, "Ada Admin", "ada-rl@acme.test", "admin").await;
    let (alice, alice_id) = app.user(&owner, "Alice Member", "alice-rl@acme.test", "member").await;
    let (bob, _) = app.user(&owner, "Bob Member", "bob-rl@acme.test", "member").await;
    let (guest, guest_id) = app.user(&owner, "Gary Guest", "gary-rl@acme.test", "guest").await;

    let (s, m) = send(
        &owner,
        Method::POST,
        app.url("/meetings"),
        json!({
            "title": "Links & Files Sync",
            "meetingType": "company",
            "date": "2026-09-01",
            "startTime": "10:00",
            "endTime": "11:00",
            "participantIds": [alice_id, guest_id],
        }),
    )
    .await;
    assert_eq!(s, 201, "{m}");
    let mid = m["id"].as_str().unwrap();

    // 1. Invalid URL validation
    for bad in ["javascript:alert(1)", "not-a-url", "", "   "] {
        let (s, _) = send(&alice, Method::POST, app.url(&format!("/meetings/{mid}/recording-links")), json!({"url": bad})).await;
        assert_eq!(s, 400, "bad url must fail: {bad:?}");
    }

    // 2. Owner, Admin, Alice (participant), and Bob (company-meeting member) all add links concurrently
    let (r1, r2, r3, r4) = tokio::join!(
        send(&owner, Method::POST, app.url(&format!("/meetings/{mid}/recording-links")), json!({"url": "https://rec.example.com/owner"})),
        send(&admin, Method::POST, app.url(&format!("/meetings/{mid}/recording-links")), json!({"url": "https://rec.example.com/admin"})),
        send(&alice, Method::POST, app.url(&format!("/meetings/{mid}/recording-links")), json!({"url": "https://rec.example.com/alice"})),
        send(&bob, Method::POST, app.url(&format!("/meetings/{mid}/recording-links")), json!({"url": "https://rec.example.com/bob"})),
    );
    assert_eq!(r1.0, 201);
    assert_eq!(r2.0, 201);
    assert_eq!(r3.0, 201);
    assert_eq!(r4.0, 201);
    let alice_lid = r3.1["id"].as_str().unwrap();
    let bob_lid = r4.1["id"].as_str().unwrap();

    // 3. Author-only edit/delete on recording links (even Admin & Owner get 403 on Bob's link)
    assert_eq!(
        send(&alice, Method::PATCH, app.url(&format!("/meetings/{mid}/recording-links/{alice_lid}")), json!({"url": "https://rec.example.com/alice-v2"}))
            .await
            .0,
        204
    );
    assert_eq!(
        send(&admin, Method::PATCH, app.url(&format!("/meetings/{mid}/recording-links/{bob_lid}")), json!({"url": "https://rec.example.com/hijack"})).await.0,
        403
    );
    assert_eq!(send(&owner, Method::DELETE, app.url(&format!("/meetings/{mid}/recording-links/{bob_lid}")), Value::Null).await.0, 403);
    assert_eq!(send(&alice, Method::DELETE, app.url(&format!("/meetings/{mid}/recording-links/{bob_lid}")), Value::Null).await.0, 403);

    // 4. Guest (even invited) cannot add, edit, or delete recording links
    assert_eq!(send(&guest, Method::POST, app.url(&format!("/meetings/{mid}/recording-links")), json!({"url": "https://rec.example.com/guest"})).await.0, 403);
    assert_eq!(
        send(&guest, Method::PATCH, app.url(&format!("/meetings/{mid}/recording-links/{alice_lid}")), json!({"url": "https://rec.example.com/g"})).await.0,
        403
    );
    assert_eq!(send(&guest, Method::DELETE, app.url(&format!("/meetings/{mid}/recording-links/{alice_lid}")), Value::Null).await.0, 403);

    // Verify canEdit flags + persistence + Markdown export
    let detail = get(&admin, app.url(&format!("/meetings/{mid}"))).await;
    let rls = detail["recordingLinks"].as_array().unwrap();
    assert_eq!(rls.len(), 4);
    assert_eq!(rls.iter().find(|r| r["id"] == alice_lid).unwrap()["canEdit"], false);
    assert_eq!(rls.iter().find(|r| r["url"] == "https://rec.example.com/admin").unwrap()["canEdit"], true);
    let md = alice.get(app.url(&format!("/meetings/{mid}/minutes.md"))).send().await.unwrap().text().await.unwrap();
    assert!(md.contains("https://rec.example.com/alice-v2") && md.contains("https://rec.example.com/bob"), "{md}");

    // 5. Individual attachments: Owner, Admin, Member upload; author-only delete; Guest blocked
    async fn upload(c: &reqwest::Client, url: String, fname: &str, bytes: &'static [u8]) -> reqwest::Response {
        let part = reqwest::multipart::Part::bytes(bytes.to_vec()).file_name(fname.to_string()).mime_str("text/plain").unwrap();
        let form = reqwest::multipart::Form::new().part("file", part);
        c.post(url).multipart(form).send().await.unwrap()
    }
    let att_url = app.url(&format!("/meetings/{mid}/attachments"));
    let u_owner = upload(&owner, att_url.clone(), "owner.txt", b"owner file").await;
    assert_eq!(u_owner.status(), 201);
    let u_admin = upload(&admin, att_url.clone(), "admin.txt", b"admin file").await;
    assert_eq!(u_admin.status(), 201);
    let u_alice = upload(&alice, att_url.clone(), "alice.txt", b"alice file").await;
    assert_eq!(u_alice.status(), 201);
    let alice_att_id = u_alice.json::<Value>().await.unwrap()[0]["id"].as_str().unwrap().to_string();
    let u_guest = upload(&guest, att_url, "guest.txt", b"guest file").await;
    assert_eq!(u_guest.status(), 403, "guest must not upload meeting attachments");

    // Empty upload rejected
    let empty_form = reqwest::multipart::Form::new();
    let empty_resp = alice.post(app.url(&format!("/meetings/{mid}/attachments"))).multipart(empty_form).send().await.unwrap();
    assert_eq!(empty_resp.status(), 400);

    // Non-authors (including Owner, Admin, Bob, Guest) cannot delete Alice's attachment; Alice can
    assert_eq!(send(&owner, Method::DELETE, app.url(&format!("/meeting-attachments/{alice_att_id}")), Value::Null).await.0, 403);
    assert_eq!(send(&admin, Method::DELETE, app.url(&format!("/meeting-attachments/{alice_att_id}")), Value::Null).await.0, 403);
    assert_eq!(send(&bob, Method::DELETE, app.url(&format!("/meeting-attachments/{alice_att_id}")), Value::Null).await.0, 403);
    assert_eq!(send(&guest, Method::DELETE, app.url(&format!("/meeting-attachments/{alice_att_id}")), Value::Null).await.0, 403);
    // Guest can still read/download attachments from a meeting they are invited to
    assert_eq!(guest.get(app.url(&format!("/meeting-attachments/{alice_att_id}"))).send().await.unwrap().status(), 200);
    // canDelete flag reflects strict author-only permissions
    let owner_detail = get(&owner, app.url(&format!("/meetings/{mid}"))).await;
    let atts = owner_detail["attachments"].as_array().unwrap();
    assert_eq!(atts.iter().find(|a| a["id"] == alice_att_id.as_str()).unwrap()["canDelete"], false);
    assert_eq!(atts.iter().find(|a| a["name"] == "owner.txt").unwrap()["canDelete"], true);
    // Author deletes own attachment
    assert_eq!(send(&alice, Method::DELETE, app.url(&format!("/meeting-attachments/{alice_att_id}")), Value::Null).await.0, 204);

    // 6. Private project meeting isolation for links and attachments
    let proj = post(&owner, app.url("/projects"), json!({"name": "Private Links", "key": "PRV"})).await;
    let proj_id = proj["id"].as_str().unwrap();
    assert_eq!(send(&owner, Method::PATCH, app.url("/projects/PRV"), json!({"defaultRole": "none"})).await.0, 200);
    let (s, pm) = send(
        &owner,
        Method::POST,
        app.url("/meetings"),
        json!({
            "title": "Private Links Sync",
            "meetingType": "project",
            "projectId": proj_id,
            "date": "2026-09-02",
            "startTime": "10:00",
            "endTime": "11:00",
            "participantIds": [],
        }),
    )
    .await;
    assert_eq!(s, 201, "{pm}");
    let pmid = pm["id"].as_str().unwrap();
    assert_eq!(send(&bob, Method::POST, app.url(&format!("/meetings/{pmid}/recording-links")), json!({"url": "https://rec.example.com/nope"})).await.0, 404);
    let part = reqwest::multipart::Part::bytes(b"secret".to_vec()).file_name("secret.txt").mime_str("text/plain").unwrap();
    let form = reqwest::multipart::Form::new().part("file", part);
    assert_eq!(bob.post(app.url(&format!("/meetings/{pmid}/attachments"))).multipart(form).send().await.unwrap().status(), 404);

    // 7. Migration 0053 backfill idempotency + author-scoped duplicate guard
    sqlx::query("UPDATE meetings SET recording_url = 'https://rec.example.com/legacy', mom_saved_by = $2::uuid WHERE id = $1::uuid")
        .bind(uuid::Uuid::parse_str(pmid).unwrap())
        .bind(uuid::Uuid::parse_str(&alice_id).unwrap())
        .execute(&app.state.db)
        .await
        .unwrap();
    let mig53 = include_str!("../migrations/0053_mom_links_and_attachment_perms.sql");
    sqlx::raw_sql(mig53).execute(&app.state.db).await.unwrap();
    sqlx::raw_sql(mig53).execute(&app.state.db).await.unwrap();
    let migrated_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM meeting_recording_links WHERE meeting_id = $1::uuid AND url = 'https://rec.example.com/legacy' AND author_id = $2::uuid",
    )
    .bind(uuid::Uuid::parse_str(pmid).unwrap())
    .bind(uuid::Uuid::parse_str(&alice_id).unwrap())
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(migrated_count, 1);

    // 8. Legacy recording_url preserved when PUT /meetings/{id}/mom omits recordingUrl
    let (s, saved) =
        send(&owner, Method::PUT, app.url(&format!("/meetings/{pmid}/mom")), json!({"points": [{"text": "Keep legacy rec", "memberIds": []}]})).await;
    assert_eq!(s, 200);
    assert_eq!(saved["recordingUrl"], "https://rec.example.com/legacy");
}

#[tokio::test(flavor = "multi_thread")]
async fn workspace_company_branding_modes_banner_and_permissions() {
    let app = spawn().await;
    let owner = app.setup(false).await;
    let (admin, _) = app.user(&owner, "Ada Admin", "ada-br@acme.test", "admin").await;
    let (member, _) = app.user(&owner, "Mel Member", "mel-br@acme.test", "member").await;
    let (guest, _) = app.user(&owner, "Gary Guest", "gary-br@acme.test", "guest").await;

    // Default branding exposes companyName=null, mode=name, bannerUrl=null
    let me0 = get(&member, app.url("/me")).await;
    assert_eq!(me0["workspace"]["branding"], json!({"companyName": null, "mode": "name", "bannerUrl": null}));

    // Owner sets company display name
    assert_eq!(
        send(&owner, Method::PUT, app.url("/admin/workspace"), json!({"branding": {"companyName": "MAIIC Ultrasys Pvt. Ltd.", "mode": "name"}})).await.0,
        204
    );
    assert_eq!(get(&member, app.url("/me")).await["workspace"]["branding"]["companyName"], "MAIIC Ultrasys Pvt. Ltd.");
    assert_eq!(get(&guest, app.url("/me")).await["workspace"]["branding"]["mode"], "name");

    // Admin switches mode and uploads a valid PNG banner
    assert_eq!(send(&admin, Method::PUT, app.url("/admin/workspace"), json!({"branding": {"mode": "banner"}})).await.0, 204);
    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";
    let put_resp = admin.put(app.url("/admin/workspace/banner")).header("content-type", "image/png").body(png.to_vec()).send().await.unwrap();
    assert_eq!(put_resp.status(), 204);

    // Reject SVG banner
    let svg_resp = admin
        .put(app.url("/admin/workspace/banner"))
        .header("content-type", "image/svg+xml")
        .body("<svg xmlns='http://www.w3.org/2000/svg'></svg>")
        .send()
        .await
        .unwrap();
    assert_eq!(svg_resp.status(), 400);

    // Reject invalid mode
    assert_eq!(send(&owner, Method::PUT, app.url("/admin/workspace"), json!({"branding": {"mode": "both"}})).await.0, 400);

    // Member and Guest can view the banner (read-only) and get 403 on mutations
    let me_mem = get(&member, app.url("/me")).await;
    assert_eq!(me_mem["workspace"]["branding"]["mode"], "banner");
    assert!(me_mem["workspace"]["branding"]["bannerUrl"].as_str().unwrap().starts_with("/api/workspace/banner?v="));
    let get_mem = member.get(app.url("/workspace/banner")).send().await.unwrap();
    assert_eq!(get_mem.status(), 200);
    assert_eq!(get_mem.headers().get("content-type").unwrap(), "image/png");
    assert_eq!(get_mem.headers().get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(guest.get(app.url("/workspace/banner")).send().await.unwrap().status(), 200);

    for client in [&member, &guest] {
        assert_eq!(send(client, Method::PUT, app.url("/admin/workspace"), json!({"branding": {"companyName": "Hack"}})).await.0, 403);
        assert_eq!(client.put(app.url("/admin/workspace/banner")).body(png.to_vec()).send().await.unwrap().status(), 403);
        assert_eq!(send(client, Method::DELETE, app.url("/admin/workspace/banner"), Value::Null).await.0, 403);
    }

    // Remove banner
    assert_eq!(send(&owner, Method::DELETE, app.url("/admin/workspace/banner"), Value::Null).await.0, 204);
    assert_eq!(member.get(app.url("/workspace/banner")).send().await.unwrap().status(), 404);
    assert_eq!(get(&member, app.url("/me")).await["workspace"]["branding"]["bannerUrl"], Value::Null);
}
