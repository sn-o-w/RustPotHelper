use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rquickjs::{Context, Function, Runtime};
use serde_json::Value;
use std::time::{Duration, Instant};

const REQUEST_KEY: &str = "O43z0dpjhgX20SCx4KAo";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct WebPoMinterState {
    runtime: Runtime,
    context: Context,
    expires_at: Instant,
}

impl WebPoMinterState {
    /// Inițializează BotGuard în QuickJS (echivalent cu bgutil SessionManager + zemer-cipher PoTokenWebView)
    pub fn init() -> Result<Self, String> {
        let html = ureq::get("https://www.youtube.com")
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| format!("YT homepage fetch failed: {e}"))?
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("YT homepage read failed: {e}"))?;

        let ytcfg_json = extract_between(&html, "ytcfg.set(", ");")
            .unwrap_or("{}");
        let ytatn_raw = extract_between(&html, "window.ytAtN(", ");")
            .ok_or_else(|| "window.ytAtN not found in homepage".to_string())?;
        let ytatn: Value = serde_json::from_str(ytatn_raw)
            .map_err(|e| format!("ytAtN parse failed: {e}"))?;

        let bg_challenge = &ytatn["R"]["bgChallenge"];
        let program = bg_challenge["program"]
            .as_str()
            .ok_or("Missing bgChallenge.program")?;
        let global_name = bg_challenge["globalName"]
            .as_str()
            .ok_or("Missing bgChallenge.globalName")?;
        let interp_path = bg_challenge["interpreterUrl"]
            ["privateDoNotAccessOrElseTrustedResourceUrlWrappedValue"]
            .as_str()
            .ok_or("Missing interpreterUrl")?;

        let interp_url = if interp_path.starts_with("//") {
            format!("https:{interp_path}")
        } else {
            interp_path.to_string()
        };

        let interp_js = ureq::get(&interp_url)
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| format!("Interpreter fetch failed: {e}"))?
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("Interpreter read failed: {e}"))?;

        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        // Limită strictă de memorie pe dispozitive low-end: max 24 MB pentru VM-ul JS
        runtime.set_memory_limit(24 * 1024 * 1024);
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;

        let botguard_response: String = context.with(|ctx| -> Result<String, String> {
            let shim = format!(
                r#"
                var window = globalThis;
                var self = globalThis;
                var location = {{ href: "https://www.youtube.com/", origin: "https://www.youtube.com", hostname: "www.youtube.com" }};
                var navigator = {{ userAgent: {ua:?}, language: "en-US", languages: ["en-US"] }};
                var document = {{
                    createElement: function() {{ return {{ style: {{}}, setAttribute: function(){{}}, getContext: function(){{ return null; }} }}; }},
                    getElementsByTagName: function() {{ return []; }},
                    cookie: ""
                }};
                var yt = {{ config_: {ytcfg} }};
                function setTimeout(fn) {{ fn(); return 0; }}
                function clearTimeout() {{}}
                "#,
                ua = USER_AGENT,
                ytcfg = ytcfg_json
            );
            ctx.eval::<(), _>(shim).map_err(|e| format!("DOM shim error: {e}"))?;
            ctx.eval::<(), _>(interp_js).map_err(|e| format!("VM load error: {e}"))?;

            let run_script = format!(
                r#"
                var _vmFns = null;
                var _webPoSignalOutput = [];
                var _bgResponse = "";
                var _vm = globalThis[{g:?}];
                _vm.a({p:?}, function(snap, shut, evt, cam) {{
                    _vmFns = snap;
                }}, true, undefined, function(){{}}, [[], []]);
                _vmFns(function(resp) {{
                    _bgResponse = resp;
                }}, [undefined, undefined, _webPoSignalOutput, undefined]);
                _bgResponse
                "#,
                g = global_name,
                p = program
            );
            let resp: String = ctx.eval(run_script).map_err(|e| format!("Snapshot error: {e}"))?;
            while ctx.execute_pending_job() {}
            Ok(resp)
        })?;

        if botguard_response.is_empty() {
            return Err("Empty botguardResponse".into());
        }

        // Cerere GenerateIT identică cu bgutil / zemer-cipher
        let it_body = serde_json::json!([REQUEST_KEY, botguard_response]).to_string();
        let it_resp_str = ureq::post("https://www.youtube.com/api/jnn/v1/GenerateIT")
            .header("User-Agent", USER_AGENT)
            .header("Content-Type", "application/json+protobuf")
            .send(&it_body)
            .map_err(|e| format!("GenerateIT failed: {e}"))?
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("GenerateIT read failed: {e}"))?;

        let it_arr: Value = serde_json::from_str(&it_resp_str)
            .map_err(|e| format!("GenerateIT JSON failed: {e}"))?;
        let integrity_token_b64 = it_arr[0].as_str().ok_or("Missing integrityToken")?;
        let ttl_secs = it_arr[1].as_u64().unwrap_or(3600).saturating_sub(600);
        let integrity_bytes = base64_url_decode(integrity_token_b64)?;

        context.with(|ctx| -> Result<(), String> {
            let arr_js = bytes_to_js_uint8array(&integrity_bytes);
            let init_minter = format!(
                "var _potMinter = null; Promise.resolve(_webPoSignalOutput[0]({arr_js})).then(function(m) {{ _potMinter = m; }});"
            );
            ctx.eval::<(), _>(init_minter).map_err(|e| format!("Minter init failed: {e}"))?;
            while ctx.execute_pending_job() {}
            Ok(())
        })?;

        Ok(Self {
            runtime,
            context,
            expires_at: Instant::now() + Duration::from_secs(ttl_secs.max(60)),
        })
    }

    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }

    pub fn mint_webpo_token(&self, content_binding: &[u8]) -> Result<String, String> {
        let raw_bytes: Vec<u8> = self.context.with(|ctx| -> Result<Vec<u8>, String> {
            let id_js = bytes_to_js_uint8array(content_binding);
            let script = format!(
                r#"
                var _minted = null;
                Promise.resolve(_potMinter({id_js})).then(function(out) {{
                    _minted = Array.from(out);
                }});
                "#
            );
            ctx.eval::<(), _>(script).map_err(|e| format!("Mint eval failed: {e}"))?;
            while ctx.execute_pending_job() {}
            let arr: Vec<u8> = ctx.eval("_minted").map_err(|e| format!("Read minted failed: {e}"))?;
            Ok(arr)
        })?;
        Ok(URL_SAFE_NO_PAD.encode(raw_bytes))
    }
}

fn bytes_to_js_uint8array(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 4 + 18);
    s.push_str("new Uint8Array([");
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        use std::fmt::Write;
        let _ = write!(s, "{b}");
    }
    s.push_str("])");
    s
}

fn base64_url_decode(s: &str) -> Result<Vec<u8>, String> {
    let std_b64 = s.replace('-', "+").replace('_', "/").replace('.', "=");
    base64::engine::general_purpose::STANDARD
        .decode(std_b64)
        .map_err(|e| format!("b64 decode failed: {e}"))
}

fn extract_between<'a>(haystack: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let s = haystack.find(start)? + start.len();
    let rest = &haystack[s..];
    let e = rest.find(end)?;
    Some(&rest[..e])
}