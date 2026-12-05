use super::{Api, Client};
use anyhow::Result;
use reqwest::Method;
use serde_json::json;
use uuid::Uuid;
use zeroize::Zeroizing;

impl Client {
    pub async fn recovery_email(&self) -> Result<Option<String>> {
        self.ensure_open()?;
        Ok(self
            .api
            .json(self.api.request(Method::GET, "/v1/account/recovery-email"))
            .await?)
    }

    pub async fn send_binding_code(&self, email: String, password: String) -> Result<()> {
        self.ensure_open()?;
        let password = Zeroizing::new(password);
        self.api
            .send(
                self.api
                    .request(Method::POST, "/v1/account/recovery-email/code")
                    .json(&json!({ "email": email, "password": &*password })),
            )
            .await?;
        Ok(())
    }

    pub async fn verify_recovery_email(&self, email: String, code: String) -> Result<String> {
        self.ensure_open()?;
        let code = Zeroizing::new(code);
        Ok(self
            .api
            .json(
                self.api
                    .request(Method::POST, "/v1/account/recovery-email/verify")
                    .json(&json!({ "email": email, "code": &*code })),
            )
            .await?)
    }

    pub async fn unbind_recovery_email(&self, password: String) -> Result<()> {
        self.ensure_open()?;
        let password = Zeroizing::new(password);
        self.api
            .send(
                self.api
                    .request(Method::DELETE, "/v1/account/recovery-email")
                    .json(&json!({ "password": &*password })),
            )
            .await?;
        Ok(())
    }

    pub async fn send_reset_code(server: &str, identifier: String) -> Result<()> {
        let api = Api::new(server)?;
        api.send(
            api.request(Method::POST, "/v1/password-reset/code")
                .json(&json!({ "identifier": identifier })),
        )
        .await?;
        Ok(())
    }

    pub async fn verify_reset_code(server: &str, identifier: String, code: String) -> Result<Uuid> {
        let api = Api::new(server)?;
        let code = Zeroizing::new(code);
        Ok(api
            .json(
                api.request(Method::POST, "/v1/password-reset/verify")
                    .json(&json!({ "identifier": identifier, "code": &*code })),
            )
            .await?)
    }

    pub async fn reset_password(server: &str, grant: Uuid, password: String) -> Result<()> {
        let api = Api::new(server)?;
        let password = Zeroizing::new(password);
        api.send(
            api.request(Method::POST, "/v1/password-reset")
                .json(&json!({ "grant": grant, "password": &*password })),
        )
        .await?;
        Ok(())
    }
}
