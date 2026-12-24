fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--hash-password") {
        let password = rpassword::prompt_password("Password: ")?;
        if password != rpassword::prompt_password("Confirm password: ")? {
            anyhow::bail!("the passwords differ");
        }
        println!("{}", server::hash_password(&password)?);
        return Ok(());
    }
    tokio::runtime::Runtime::new()?.block_on(server::run())
}
