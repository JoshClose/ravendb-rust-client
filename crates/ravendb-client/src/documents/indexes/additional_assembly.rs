//! Port of `Raven.Client/Documents/Indexes/AdditionalAssembly.cs`.

use super::field_options::eq_ignore_case;
use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};

/// Port of `AdditionalAssembly`: a .NET assembly (from the server's runtime, a path or a
/// NuGet package) or a set of `using` directives that a C# index's maps can use.
///
/// ```
/// use ravendb_client::documents::indexes::AdditionalAssembly;
///
/// let assembly = AdditionalAssembly::from_nuget("Bogus", "34.0.2", None)?
///     .with_usings(["Bogus"]);
/// assert_eq!(assembly.package_name(), Some("Bogus"));
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AdditionalAssembly {
    #[serde(default)]
    assembly_name: Option<String>,
    #[serde(default)]
    assembly_path: Option<String>,
    #[serde(default)]
    package_name: Option<String>,
    #[serde(default)]
    package_version: Option<String>,
    #[serde(default)]
    package_source_url: Option<String>,
    #[serde(default)]
    usings: Option<Vec<String>>,
}

impl AdditionalAssembly {
    /// Port of `OnlyUsings(usings)`: `using` directives only. Fails if there are none.
    pub fn only_usings<I, S>(usings: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let assembly = Self::default().with_usings(usings);
        if assembly.usings().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'usings')",
            ));
        }
        Ok(assembly)
    }

    /// Port of `FromRuntime(assemblyName)`: an assembly from the server's runtime.
    pub fn from_runtime(assembly_name: impl Into<String>) -> Result<Self> {
        let assembly_name = required(assembly_name.into(), "assemblyName")?;
        Ok(Self {
            assembly_name: Some(assembly_name),
            ..Self::default()
        })
    }

    /// Port of `FromPath(assemblyPath)`: an assembly file on the server.
    pub fn from_path(assembly_path: impl Into<String>) -> Result<Self> {
        let assembly_path = required(assembly_path.into(), "assemblyPath")?;
        Ok(Self {
            assembly_path: Some(assembly_path),
            ..Self::default()
        })
    }

    /// Port of `FromNuGet(packageName, packageVersion, packageSourceUrl)`: a NuGet package,
    /// from nuget.org unless `package_source_url` names another feed.
    pub fn from_nuget(
        package_name: impl Into<String>,
        package_version: impl Into<String>,
        package_source_url: Option<&str>,
    ) -> Result<Self> {
        let package_name = required(package_name.into(), "packageName")?;
        let package_version = required(package_version.into(), "packageVersion")?;
        Ok(Self {
            package_name: Some(package_name),
            package_version: Some(package_version),
            package_source_url: package_source_url.map(str::to_owned),
            ..Self::default()
        })
    }

    /// Sets the `using` directives (C#'s `usings` argument). Duplicates are dropped, as in
    /// C#'s `HashSet`.
    pub fn with_usings<I, S>(mut self, usings: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut set: Vec<String> = Vec::new();
        for using in usings {
            let using = using.into();
            if !set.contains(&using) {
                set.push(using);
            }
        }
        self.usings = Some(set);
        self
    }

    /// Port of `AssemblyName`.
    pub fn assembly_name(&self) -> Option<&str> {
        self.assembly_name.as_deref()
    }

    /// Port of `AssemblyPath`.
    pub fn assembly_path(&self) -> Option<&str> {
        self.assembly_path.as_deref()
    }

    /// Port of `PackageName`.
    pub fn package_name(&self) -> Option<&str> {
        self.package_name.as_deref()
    }

    /// Port of `PackageVersion`.
    pub fn package_version(&self) -> Option<&str> {
        self.package_version.as_deref()
    }

    /// Port of `PackageSourceUrl`.
    pub fn package_source_url(&self) -> Option<&str> {
        self.package_source_url.as_deref()
    }

    /// Port of `Usings`.
    pub fn usings(&self) -> &[String] {
        self.usings.as_deref().unwrap_or_default()
    }
}

fn required(value: String, name: &str) -> Result<String> {
    if value.trim().is_empty() {
        return Err(Error::invalid_argument(format!(
            "'{name}' cannot be null or whitespace (Parameter '{name}')"
        )));
    }
    Ok(value)
}

/// C#'s `Equals`: names, paths and packages compare case-insensitively, and the usings as
/// sets, which must both be present.
impl PartialEq for AdditionalAssembly {
    fn eq(&self, other: &Self) -> bool {
        fn same(a: &Option<String>, b: &Option<String>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => eq_ignore_case(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        same(&self.assembly_name, &other.assembly_name)
            && same(&self.assembly_path, &other.assembly_path)
            && same(&self.package_name, &other.package_name)
            && same(&self.package_version, &other.package_version)
            && same(&self.package_source_url, &other.package_source_url)
            && match (&self.usings, &other.usings) {
                (Some(a), Some(b)) => a.len() == b.len() && a.iter().all(|using| b.contains(using)),
                _ => false,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_like_csharp() {
        let assembly = AdditionalAssembly::from_nuget(
            "Bogus",
            "34.0.2",
            Some("https://api.nuget.org/v3/index.json"),
        )
        .unwrap()
        .with_usings(["Bogus", "Bogus.DataSets", "Bogus"]);
        assert_eq!(
            serde_json::to_string(&assembly).unwrap(),
            r#"{"AssemblyName":null,"AssemblyPath":null,"PackageName":"Bogus","PackageVersion":"34.0.2","PackageSourceUrl":"https://api.nuget.org/v3/index.json","Usings":["Bogus","Bogus.DataSets"]}"#
        );
    }

    #[test]
    fn validates_arguments() {
        assert!(AdditionalAssembly::from_runtime(" ").is_err());
        assert!(AdditionalAssembly::from_path("").is_err());
        assert!(AdditionalAssembly::from_nuget("x", " ", None).is_err());
        assert!(AdditionalAssembly::only_usings(Vec::<String>::new()).is_err());
        assert_eq!(
            AdditionalAssembly::only_usings(["System.Text"])
                .unwrap()
                .usings(),
            ["System.Text"]
        );
    }

    #[test]
    fn compares_like_csharp() {
        let a = AdditionalAssembly::from_runtime("System.Net.Http")
            .unwrap()
            .with_usings(["a", "b"]);
        let b = AdditionalAssembly::from_runtime("system.net.http")
            .unwrap()
            .with_usings(["b", "a"]);
        assert_eq!(a, b);
        // Without usings C# never considers two assemblies equal.
        let c = AdditionalAssembly::from_runtime("System.Net.Http").unwrap();
        assert_ne!(c, c.clone());
    }
}
