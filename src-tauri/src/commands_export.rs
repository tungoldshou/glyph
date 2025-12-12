
#[tauri::command]
pub async fn export_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<String, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        guard.clone().ok_or("Unauthorized")?
    };

    let rows = sqlx::query(
        "SELECT title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category FROM entries"
    )
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut wtr = csv::Writer::from_writer(vec![]);

    // Write header
    wtr.write_record(&["title", "username", "password", "notes", "totp", "url", "category"])
        .map_err(|e| e.to_string())?;

    for row in rows {
        let title: String = row.get("title");
        let username: Option<String> = row.get("username");
        let encrypted_password: String = row.get("encrypted_password");
        let encrypted_notes: Option<String> = row.get("encrypted_notes");
        let encrypted_totp_secret: Option<String> = row.get("encrypted_totp_secret");
        let url: Option<String> = row.get("url");
        let category: Option<String> = row.get("category");

        let password = encryption::decrypt(&encrypted_password, &key)?;
        let notes = match encrypted_notes {
            Some(n) => encryption::decrypt(&n, &key)?,
            None => "".to_string(),
        };
        let totp = match encrypted_totp_secret {
            Some(t) => encryption::decrypt(&t, &key)?,
            None => "".to_string(),
        };

        wtr.write_record(&[
            title,
            username.unwrap_or_default(),
            password,
            notes,
            totp,
            url.unwrap_or_default(),
            category.unwrap_or_default(),
        ]).map_err(|e| e.to_string())?;
    }

    let data = String::from_utf8(wtr.into_inner().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    Ok(data)
}
