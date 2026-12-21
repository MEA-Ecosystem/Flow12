//! Node HTTP Request.

use crate::executor::render;
use crate::model::HttpMethod;
use crate::variables::VariableStore;
use std::collections::HashMap;
use std::time::Duration;
use ureq::http::Request;
use ureq::Agent;

const TIMEOUT: Duration = Duration::from_secs(30);

/// POST JSON tanpa merender template, untuk node Telegram/Discord yang
/// teksnya sudah final (supaya `{{var.X}}` di dalam data tidak diperluas lagi).
/// Pesan error memuat `label` dan balasan server, tidak memuat URL (URL
/// berisi token). Output = body respons (boleh kosong).
pub fn post_json(label: &str, url: &str, json: &str) -> Result<String, String> {
    let agent: Agent = Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let request = Request::builder()
        .method("POST")
        .uri(url)
        .header("Content-Type", "application/json")
        .body(json.to_string())
        .map_err(|_| format!("{label} gagal: URL tidak valid"))?;
    let mut response = agent
        .run(request)
        .map_err(|e| format!("{label} gagal: {e}"))?;
    let status = response.status();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("{label} gagal: {e}"))?;
    if !status.is_success() {
        let detail: String = text.chars().take(300).collect();
        return Err(format!("{label} gagal: status {status}: {detail}"));
    }
    Ok(text)
}

/// Output = body respons. Status di luar 2xx dianggap gagal.
/// `{{prev.output}}` dan `{{var.NAMA}}` berlaku di URL, nilai header, dan
/// body — jadi header seperti `Authorization: Bearer {{var.API_KEY}}` bisa
/// memakai secret tanpa isinya pernah tersimpan di definisi workflow.
pub fn request(
    url: &str,
    method: HttpMethod,
    headers: &HashMap<String, String>,
    body: Option<&str>,
    prev: &str,
    vars: &VariableStore,
) -> Result<String, String> {
    let url = render(url, prev, vars)?;
    let verb = match method {
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
        HttpMethod::Put => "PUT",
        HttpMethod::Patch => "PATCH",
        HttpMethod::Delete => "DELETE",
    };

    let mut rendered_headers = Vec::with_capacity(headers.len());
    for (name, value) in headers {
        rendered_headers.push((name.clone(), render(value, prev, vars)?));
    }

    let mut builder = Request::builder().method(verb).uri(&url);
    for (name, value) in &rendered_headers {
        builder = builder.header(name, value);
    }

    let agent: Agent = Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .allow_non_standard_methods(true)
        .build()
        .into();

    let fail = |e: String| format!("{verb} {url} gagal: {e}");
    let response = match body {
        Some(body) => {
            let rendered_body = render(body, prev, vars)?;
            builder
                .body(rendered_body)
                .map_err(|e| fail(e.to_string()))
                .and_then(|r| agent.run(r).map_err(|e| fail(e.to_string())))
        }
        None if matches!(method, HttpMethod::Get | HttpMethod::Delete) => builder
            .body(())
            .map_err(|e| fail(e.to_string()))
            .and_then(|r| agent.run(r).map_err(|e| fail(e.to_string()))),
        None => builder
            .body(String::new())
            .map_err(|e| fail(e.to_string()))
            .and_then(|r| agent.run(r).map_err(|e| fail(e.to_string()))),
    };

    let mut response = response?;
    let status = response.status();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| fail(e.to_string()))?;

    if !status.is_success() {
        return Err(fail(format!("status {status}: {text}")));
    }
    Ok(text)
}
