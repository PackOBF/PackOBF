use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Debug, Default, PartialEq, Hash, Eq)]
pub struct Identifier {
    pub namespace: String,
    pub path: String,
}

impl Identifier {
    pub fn new(namespace: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            path: path.into(),
        }
    }

    pub fn parse(identifier: &str) -> Self {
        match identifier.split_once(':') {
            Some((namespace, path)) => Self::new(namespace, path),
            None => Self::new("minecraft", identifier),
        }
    }
}

impl From<&vanilla_mcdoc_rs::Identifier> for Identifier {
    fn from(id: &vanilla_mcdoc_rs::Identifier) -> Self {
        Self {
            namespace: id.namespace.clone(),
            path: id.path.clone(),
        }
    }
}

impl From<vanilla_mcdoc_rs::Identifier> for Identifier {
    fn from(id: vanilla_mcdoc_rs::Identifier) -> Self {
        Self {
            namespace: id.namespace,
            path: id.path,
        }
    }
}

impl From<&Identifier> for vanilla_mcdoc_rs::Identifier {
    fn from(id: &Identifier) -> Self {
        Self {
            namespace: id.namespace.clone(),
            path: id.path.clone(),
        }
    }
}

impl From<Identifier> for vanilla_mcdoc_rs::Identifier {
    fn from(id: Identifier) -> Self {
        Self {
            namespace: id.namespace,
            path: id.path,
        }
    }
}

impl std::fmt::Display for Identifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.namespace == "minecraft" {
            write!(f, "{}", self.path)
        } else {
            write!(f, "{}:{}", self.namespace, self.path)
        }
    }
}

impl Serialize for Identifier {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Identifier {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(Self::parse(&String::deserialize(deserializer)?))
    }
}
