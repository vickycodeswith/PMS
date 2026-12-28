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
