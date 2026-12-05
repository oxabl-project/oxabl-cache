use laravel::auth::{Authenticatable, MustVerifyEmail, RememberToken};
use laravel::hash::PasswordHash;
use laravel::mail::Address;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

/// An account of the hosted service. Self-hosted, the app has no accounts and this table stays empty.
#[model]
#[derive(Authenticatable, MustVerifyEmail)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    /// `None` for an account made through a provider, until a password is set.
    #[serde(skip)]
    pub password: Option<PasswordHash>,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    /// When the deployer made the account an operator of the console (`operator:grant`); `None`
    /// for everyone else. No page grants it.
    #[serde(skip)]
    pub operator_since: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl User {
    pub fn has_password(&self) -> bool {
        self.password.is_some()
    }

    /// An operator of the console: the role, and an email the account has verified.
    pub fn is_operator(&self) -> bool {
        self.operator_since.is_some() && self.email_verified_at.is_some()
    }
}

impl From<&User> for Address {
    fn from(user: &User) -> Self {
        Address::new(&user.email).with_name(&user.name)
    }
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            name: fake.name(),
            email: fake.unique().email(),
            email_verified_at: laravel::now(),
            password: "password",
        })
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified_at(None::<Timestamp>))
    }

    /// An account made through a provider, which has no password.
    pub fn without_password(self) -> Self {
        self.state(|user, _| user.password(None::<PasswordHash>))
    }
}
