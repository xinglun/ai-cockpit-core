use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    time::Duration,
};

use cockpit_release::manifest::ReleaseManifest;

const REQUEST_LIMIT: u64 = 8192;
const IO_TIMEOUT: Duration = Duration::from_secs(5);

pub fn serve(
    manifest: &ReleaseManifest,
    dist: &Path,
    target: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let record = manifest
        .artifacts()
        .iter()
        .find(|artifact| artifact.target == target && artifact.os == "macos")
        .ok_or_else(|| format!("release manifest has no Formula archive for target {target}"))?;
    let route = format!("/{}/{}", manifest.tag, record.archive.filename);
    let mut archive = File::open(dist.join(&record.archive.filename))?;
    let metadata = archive.metadata()?;
    if !metadata.is_file() || metadata.len() != record.archive.bytes {
        return Err("staged Formula archive does not match the manifest size".into());
    }

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    println!("{}", listener.local_addr()?.port());
    io::stdout().flush()?;

    for connection in listener.incoming() {
        let mut stream = connection?;
        if let Err(error) = respond(&mut stream, &route, &mut archive, metadata.len()) {
            eprintln!("Formula smoke request ended: {error}");
        }
    }
    Ok(())
}

fn respond(stream: &mut TcpStream, route: &str, archive: &mut File, length: u64) -> io::Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut reader = BufReader::new((&mut *stream).take(REQUEST_LIMIT));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let fields: Vec<_> = line.split_ascii_whitespace().collect();
    let [method, path, "HTTP/1.0" | "HTTP/1.1"] = fields.as_slice() else {
        return reply(stream, "400 Bad Request", 0);
    };
    let mut header = Vec::new();
    loop {
        header.clear();
        if reader.read_until(b'\n', &mut header)? == 0 {
            return reply(stream, "400 Bad Request", 0);
        }
        if header == b"\r\n" || header == b"\n" {
            break;
        }
    }
    if *path != route {
        return reply(stream, "404 Not Found", 0);
    }
    if !matches!(*method, "GET" | "HEAD") {
        return reply(stream, "405 Method Not Allowed", 0);
    }
    reply(stream, "200 OK", length)?;
    if *method == "GET" {
        archive.seek(SeekFrom::Start(0))?;
        io::copy(&mut (&mut *archive).take(length), stream)?;
    }
    Ok(())
}

fn reply(stream: &mut TcpStream, status: &str, length: u64) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.0 {status}\r\nContent-Type: application/gzip\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )
}
