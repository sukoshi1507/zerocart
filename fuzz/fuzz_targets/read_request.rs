// SPDX-License-Identifier: GPL-3.0-or-later
//! The bytes any device of the network can send to ZeroSend: requests, their bodies, and answers.
#![no_main]
use libfuzzer_sys::fuzz_target;
use std::io::BufReader;
use zerocart_send::http::{read_request, read_response, Body};

fuzz_target!(|data: &[u8]| {
    let mut r = BufReader::new(data);
    while let Ok(Some(req)) = read_request(&mut r) {
        let Ok(mut body) = Body::new(&mut r, &req) else { break };
        if body.json().is_err() || body.drain().is_err() {
            break;
        }
    }
    let _ = read_response(&mut BufReader::new(data));
});
