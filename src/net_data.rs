use serde_json::Value;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WinHttpQueryHeaders, WINHTTP_QUERY_STATUS_CODE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
};

use crate::config::Language;
use crate::gfx::wide;

#[derive(Debug, Clone)]
pub struct HourlyForecast {
    pub hour_label: String,
    pub temp_c: f32,
    pub wmo_code: i64,
    pub is_day: bool,
}

#[derive(Debug, Clone)]
pub struct DailyForecast {
    pub day_label: String,
    pub low_c: f32,
    pub high_c: f32,
    pub wmo_code: i64,
}

#[derive(Debug, Clone)]
pub struct WeatherData {
    pub city: String,
    pub temp_c: f32,
    pub feels_like_c: f32,
    pub humidity_pct: u8,
    pub wind_kmh: f32,
    pub high_c: f32,
    pub low_c: f32,
    pub wmo_code: i64,
    pub is_day: bool,
    pub condition: String,
    pub sunrise: String,
    pub sunset: String,
    pub hourly: Vec<HourlyForecast>,
    pub daily: Vec<DailyForecast>,
}

impl Default for WeatherData {
    fn default() -> Self {
        Self {
            city: String::new(),
            temp_c: 0.0,
            feels_like_c: 0.0,
            humidity_pct: 0,
            wind_kmh: 0.0,
            high_c: 0.0,
            low_c: 0.0,
            wmo_code: -1,
            is_day: true,
            condition: String::new(),
            sunrise: String::new(),
            sunset: String::new(),
            hourly: Vec::new(),
            daily: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StockQuote {
    pub symbol: String,
    pub price: f32,
    pub change_pct: f32,
    pub sparkline: Vec<f32>,
}

pub fn default_stocks(_tickers: &[String]) -> Vec<StockQuote> {
    Vec::new()
}

// Gregorian weekday, Sunday = 0.
fn date_weekday(date: &str) -> Option<usize> {
    let mut parts = date.split('-');
    let mut y: i32 = parts.next()?.parse().ok()?;
    let m: i32 = parts.next()?.parse().ok()?;
    let d: i32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) { return None; }
    let offsets = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    if m < 3 { y -= 1; }
    Some((y + y / 4 - y / 100 + y / 400 + offsets[(m - 1) as usize] + d).rem_euclid(7) as usize)
}

pub(crate) fn winhttp_get(host: &str, path: &str) -> Option<String> {
    unsafe {
        let ua = wide("AetherInterface/2.5");
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(h_session, 6000, 6000, 8000, 8000);

        let whost = wide(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(whost.as_ptr()), 443, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let verb = wide("GET");
        let wpath = wide(path);
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(wpath.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let mut body = Vec::new();
        let sent = WinHttpSendRequest(h_request, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok();

        let mut status = 0u32;
        let mut status_len = 4u32;
        let success = sent && WinHttpQueryHeaders(h_request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(), Some(&mut status as *mut _ as *mut _), &mut status_len, std::ptr::null_mut()).is_ok()
            && (200..300).contains(&status);
        let mut complete = success;
        if success {
            loop {
                let mut avail = 0u32;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() {
                    complete = false;
                    break;
                }
                if avail == 0 {
                    break;
                }
                let to_read = avail.min(16384) as usize;
                let mut chunk = vec![0u8; to_read];
                let mut read = 0u32;
                if WinHttpReadData(
                    h_request,
                    chunk.as_mut_ptr() as *mut _,
                    to_read as u32,
                    &mut read,
                )
                .is_err()
                    || read == 0
                {
                    complete = false;
                    break;
                }
                body.extend_from_slice(&chunk[..read as usize]);
                if body.len() > 262_144 {
                    complete = false;
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);

        if !complete || body.is_empty() {
            None
        } else {
            String::from_utf8(body).ok()
        }
    }
}

pub(crate) fn url_encode_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn wmo_code_to_text(code: i64, lang: Language) -> &'static str {
    match (code, lang) {
        (0, Language::Es) => "Despejado",
        (0, Language::En) => "Clear",
        (1 | 2, Language::Es) => "Intervalos nubosos",
        (1 | 2, Language::En) => "Partly Cloudy",
        (3, Language::Es) => "Nublado",
        (3, Language::En) => "Cloudy",
        (45 | 48, Language::Es) => "Niebla",
        (45 | 48, Language::En) => "Foggy",
        (51..=57, Language::Es) => "Llovizna",
        (51..=57, Language::En) => "Drizzle",
        (61..=67 | 80..=82, Language::Es) => "Lluvia",
        (61..=67 | 80..=82, Language::En) => "Rain",
        (71..=77 | 85 | 86, Language::Es) => "Nieve",
        (71..=77 | 85 | 86, Language::En) => "Snow",
        (95..=99, Language::Es) => "Tormenta",
        (95..=99, Language::En) => "Thunderstorm",
        (_, Language::Es) => "Templado",
        (_, Language::En) => "Mild",
    }
}

/// Fetches current + 6-hour hourly + 5-day forecast in ONE single lightweight Open-Meteo call!
pub fn fetch_weather(city: &str, lang: Language) -> Option<WeatherData> {
    let encoded = url_encode_simple(city.trim());
    if encoded.is_empty() {
        return None;
    }
    let geo_path = format!("/v1/search?name={}&count=1&format=json", encoded);
    let geo_json = winhttp_get("geocoding-api.open-meteo.com", &geo_path)?;
    let geo: Value = serde_json::from_str(&geo_json).ok()?;
    let first = geo.get("results")?.as_array()?.first()?;
    let lat = first.get("latitude")?.as_f64()?;
    let lon = first.get("longitude")?.as_f64()?;
    let resolved_name = first
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(city)
        .to_string();

    let wx_path = format!(
        "/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset&timezone=auto&forecast_days=5",
        lat, lon
    );
    let wx_json = winhttp_get("api.open-meteo.com", &wx_path)?;
    let wx: Value = serde_json::from_str(&wx_json).ok()?;
    let cur = wx.get("current")?;
    let temp = cur.get("temperature_2m")?.as_f64()? as f32;
    let feels_like = cur.get("apparent_temperature").and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(temp);
    let humidity = cur.get("relative_humidity_2m").and_then(|v| v.as_f64()).map(|v| v.clamp(0.0, 100.0) as u8).unwrap_or(50);
    let wind_kmh = cur.get("wind_speed_10m").and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(8.0);
    let code = cur.get("weather_code").and_then(|v| v.as_i64()).unwrap_or(0);
    let is_day = cur.get("is_day").and_then(|v| v.as_i64()).unwrap_or(1) == 1;

    // Parse 6 hourly points starting from current local hour
    let current_time = cur.get("time")?.as_str()?;
    let current_hour = current_time.get(..13)?;
    let mut hourly = Vec::new();
    if let Some(h_obj) = wx.get("hourly") {
        let temps = h_obj.get("temperature_2m").and_then(|v| v.as_array());
        let codes = h_obj.get("weather_code").and_then(|v| v.as_array());
        let days = h_obj.get("is_day").and_then(|v| v.as_array());
        let times = h_obj.get("time").and_then(|v| v.as_array())?;
        let cur_hour_idx = times.iter().position(|t| t.as_str().is_some_and(|s| s.starts_with(current_hour)))?;
        if let (Some(ts), Some(cs)) = (temps, codes) {
            for offset in 0..6 {
                let idx = cur_hour_idx + offset;
                if let (Some(tv), Some(cv)) = (ts.get(idx).and_then(|v| v.as_f64()), cs.get(idx).and_then(|v| v.as_i64())) {
                    let hr = times.get(idx).and_then(|v| v.as_str())
                        .and_then(|s| s.get(11..13)).and_then(|s| s.parse::<u16>().ok())?;
                    let label = if offset == 0 {
                        match lang {
                            Language::Es => "Ahora".into(),
                            Language::En => "Now".into(),
                        }
                    } else {
                        format!("{:02}h", hr)
                    };
                    let d_flag = days
                        .and_then(|a| a.get(idx))
                        .and_then(|v| v.as_i64())
                        .map(|x| x == 1)
                        .unwrap_or((7..20).contains(&hr));
                    hourly.push(HourlyForecast {
                        hour_label: label,
                        temp_c: tv as f32,
                        wmo_code: cv,
                        is_day: d_flag,
                    });
                }
            }
        }
    }

    // Parse 5-day forecast
    let days_es = ["Dom", "Lun", "Mar", "Mié", "Jue", "Vie", "Sáb"];
    let days_en = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let mut daily = Vec::new();
    let (mut high, mut low) = (temp, temp);
    let mut sunrise = String::new();
    let mut sunset = String::new();

    if let Some(d_obj) = wx.get("daily") {
        if let Some(sr) = d_obj.get("sunrise").and_then(|v| v.as_array()).and_then(|a| a.first()).and_then(|v| v.as_str()) {
            if let Some(hhmm) = sr.split('T').nth(1) {
                sunrise = hhmm.chars().take(5).collect();
            }
        }
        if let Some(ss) = d_obj.get("sunset").and_then(|v| v.as_array()).and_then(|a| a.first()).and_then(|v| v.as_str()) {
            if let Some(hhmm) = ss.split('T').nth(1) {
                sunset = hhmm.chars().take(5).collect();
            }
        }
        let maxs = d_obj.get("temperature_2m_max").and_then(|v| v.as_array());
        let mins = d_obj.get("temperature_2m_min").and_then(|v| v.as_array());
        let codes = d_obj.get("weather_code").and_then(|v| v.as_array());
        if let (Some(mxs), Some(mns)) = (maxs, mins) {
            if let Some(v) = mxs.first().and_then(|v| v.as_f64()) {
                high = v as f32;
            }
            if let Some(v) = mns.first().and_then(|v| v.as_f64()) {
                low = v as f32;
            }
            for i in 0..mxs.len().min(5) {
                let d_lbl = if i == 0 {
                    match lang {
                        Language::Es => "Hoy".into(),
                        Language::En => "Today".into(),
                    }
                } else {
                    let date = d_obj.get("time").and_then(|v| v.as_array())
                        .and_then(|a| a.get(i)).and_then(|v| v.as_str())?;
                    let dow = date_weekday(date)?;
                    match lang {
                        Language::Es => days_es[dow].into(),
                        Language::En => days_en[dow].into(),
                    }
                };
                daily.push(DailyForecast {
                    day_label: d_lbl,
                    low_c: mns.get(i).and_then(|v| v.as_f64()).unwrap_or(low as f64) as f32,
                    high_c: mxs.get(i).and_then(|v| v.as_f64()).unwrap_or(high as f64) as f32,
                    wmo_code: codes
                        .and_then(|c| c.get(i))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(code),
                });
            }
        }
    }

    Some(WeatherData {
        city: resolved_name,
        temp_c: temp,
        feels_like_c: feels_like,
        humidity_pct: humidity,
        wind_kmh,
        high_c: high,
        low_c: low,
        wmo_code: code,
        is_day,
        condition: wmo_code_to_text(code, lang).to_string(),
        sunrise,
        sunset,
        hourly,
        daily,
    })
}

pub fn fetch_stock_quote(symbol: &str) -> Option<StockQuote> {
    let clean = symbol.trim();
    if clean.is_empty() {
        return None;
    }
    let path = format!(
        "/v8/finance/chart/{}?range=1d&interval=15m",
        url_encode_simple(clean)
    );
    let json = winhttp_get("query1.finance.yahoo.com", &path)?;
    let v: Value = serde_json::from_str(&json).ok()?;
    let res = v.get("chart")?.get("result")?.as_array()?.first()?;
    let meta = res.get("meta")?;
    let price = meta.get("regularMarketPrice")?.as_f64()? as f32;
    let prev = meta
        .get("chartPreviousClose")
        .or_else(|| meta.get("previousClose"))
        .and_then(|x| x.as_f64())
        .map(|x| x as f32)
        .unwrap_or(price);

    let change_pct = if prev.abs() > 0.0001 {
        ((price - prev) / prev) * 100.0
    } else {
        0.0
    };

    let mut points = Vec::new();
    if let Some(closes) = res
        .get("indicators")
        .and_then(|i| i.get("quote"))
        .and_then(|q| q.as_array())
        .and_then(|a| a.first())
        .and_then(|q| q.get("close"))
        .and_then(|c| c.as_array())
    {
        for c in closes {
            if let Some(val) = c.as_f64() {
                points.push(val as f32);
            }
        }
    }
    if points.len() < 2 {
        points = vec![prev, price];
    }

    Some(StockQuote {
        symbol: clean.to_uppercase(),
        price,
        change_pct,
        sparkline: points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_weather_and_stocks_are_unavailable() {
        let w = WeatherData::default();
        assert!(w.city.is_empty());
        assert!(w.hourly.is_empty());
        assert!(w.daily.is_empty());

        let st = default_stocks(&["nvda".to_string(), "aapl".to_string()]);
        assert!(st.is_empty());
        assert_eq!(date_weekday("2026-12-22"), Some(2));
    }

    #[test]
    fn url_encode_handles_spaces_and_accents() {
        assert_eq!(url_encode_simple("New York"), "New%20York");
        assert_eq!(url_encode_simple("Málaga"), "M%C3%A1laga");
    }
}
