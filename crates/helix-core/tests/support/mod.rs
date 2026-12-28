use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

pub async fn serve(
    tasks: &mut tokio::task::JoinSet<std::io::Result<()>>,
    prefix: &'static [u8],
    body: &'static str,
) -> anyhow::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tasks.spawn(async move {
        let (mut stream, _) = listener.accept().await?;
        let mut buf = [0; 4096];
        let n = stream.read(&mut buf).await?;
        assert!(buf[..n].starts_with(prefix));
        if !body.is_empty() {
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await?;
        }
        Ok(())
    });
    Ok(url)
}
