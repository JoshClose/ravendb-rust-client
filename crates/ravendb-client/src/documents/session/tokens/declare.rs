//! Ports of `DeclareToken.cs` and `LoadToken.cs`.

/// Port of `DeclareToken`: a JavaScript function (or time-series function) declared at the
/// top of a query, for use in its `select`.
///
/// ```
/// use ravendb_client::documents::session::tokens::DeclareToken;
///
/// let token = DeclareToken::create_function("output", "return u.Name;", Some("u"));
/// assert_eq!(
///     token.to_string(),
///     "declare function output(u) {\nreturn u.Name;\n}\n"
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclareToken {
    name: String,
    parameters: Option<String>,
    body: String,
    time_series: bool,
}

impl DeclareToken {
    /// Port of `DeclareToken.CreateFunction`.
    pub fn create_function(
        name: impl Into<String>,
        body: impl Into<String>,
        parameters: Option<&str>,
    ) -> Self {
        Self {
            name: name.into(),
            parameters: parameters.map(str::to_owned),
            body: body.into(),
            time_series: false,
        }
    }

    /// Port of `DeclareToken.CreateTimeSeries`.
    pub fn create_time_series(
        name: impl Into<String>,
        body: impl Into<String>,
        parameters: Option<&str>,
    ) -> Self {
        Self {
            time_series: true,
            ..Self::create_function(name, body, parameters)
        }
    }

    /// Port of `Name`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Port of `Parameters`.
    pub fn parameters(&self) -> Option<&str> {
        self.parameters.as_deref()
    }

    /// Port of `Body`.
    pub fn body(&self) -> &str {
        &self.body
    }

    /// Port of `WriteTo`. C# uses `Environment.NewLine`; this writes `\n` on every platform,
    /// which the server reads the same way.
    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("declare ");
        writer.push_str(if self.time_series {
            "timeseries "
        } else {
            "function "
        });
        writer.push_str(&self.name);
        writer.push('(');
        if let Some(parameters) = &self.parameters {
            writer.push_str(parameters);
        }
        writer.push_str(") {\n");
        writer.push_str(&self.body);
        writer.push_str("\n}\n");
    }
}

impl std::fmt::Display for DeclareToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut text = String::new();
        self.write_to(&mut text);
        f.write_str(&text)
    }
}

/// Port of `LoadToken`: `load <argument> as <alias>`, a related document loaded for the
/// `select` of a query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadToken {
    /// Port of `Argument`: the path of the id to load (`u.Company`).
    pub argument: String,
    /// Port of `Alias`: the name the loaded document gets.
    pub alias: String,
}

impl LoadToken {
    /// Port of `LoadToken.Create`.
    pub fn create(argument: impl Into<String>, alias: impl Into<String>) -> Self {
        Self {
            argument: argument.into(),
            alias: alias.into(),
        }
    }

    /// Port of `WriteTo`.
    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str(&self.argument);
        writer.push_str(" as ");
        writer.push_str(&self.alias);
    }
}
