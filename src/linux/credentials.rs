use gpui_kit::block_on;
use oo7::Keyring;
use std::io;

const KEY: &str = "target";
const USER: &str = "user";

fn told(error: oo7::Error) -> io::Error {
    io::Error::other(error)
}

pub fn read(target: &str) -> io::Result<Option<(String, String)>> {
    block_on(async {
        let keyring = Keyring::new().await?;
        match keyring.search_items(&[(KEY, target)]).await?.first() {
            Some(item) => {
                item.unlock().await?;
                let user = item.attributes().await?.remove(USER).unwrap_or_default();
                item.secret().await.map(|secret| Some((user, secret)))
            }
            None => Ok(None),
        }
    })
    .map_err(told)?
    .map(|(user, secret)| {
        String::from_utf8(secret.as_bytes().to_vec())
            .map(|secret| (user, secret))
            .map_err(io::Error::other)
    })
    .transpose()
}

pub fn write(target: &str, user: &str, secret: &str) -> io::Result<()> {
    block_on(async {
        let keyring = Keyring::new().await?;
        keyring.unlock().await?;
        keyring.delete(&[(KEY, target)]).await?;
        keyring
            .create_item(target, &[(KEY, target), (USER, user)], secret, true)
            .await
    })
    .map_err(told)
}

pub fn delete(target: &str) -> io::Result<()> {
    block_on(async { Keyring::new().await?.delete(&[(KEY, target)]).await }).map_err(told)
}
