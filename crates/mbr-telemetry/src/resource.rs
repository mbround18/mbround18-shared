//! The `OTel` `Resource` for this process (research R9).

use opentelemetry::KeyValue;
use opentelemetry_sdk::Resource;
use opentelemetry_semantic_conventions::resource as semconv;

use crate::config::TelemetryConfig;

/// Keys set explicitly; `OTEL_RESOURCE_ATTRIBUTES` cannot override them.
pub(crate) const RESERVED: &[&str] = &[
    semconv::SERVICE_NAME,
    semconv::SERVICE_VERSION,
    semconv::SERVICE_INSTANCE_ID,
    semconv::DEPLOYMENT_ENVIRONMENT_NAME,
    LEGACY_ENVIRONMENT,
];

/// Dashboards built before the semconv rename still key on this.
const LEGACY_ENVIRONMENT: &str = "deployment.environment";

/// Build the resource. `service.instance.id` is a fresh UUID when the config has none.
pub(crate) fn build(config: &TelemetryConfig) -> Resource {
    let instance_id = config
        .service_instance_id
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut attributes: Vec<KeyValue> = config
        .resource_attributes
        .iter()
        .filter(|(k, _)| !RESERVED.contains(&k.as_str()))
        .map(|(k, v)| KeyValue::new(k.clone(), v.clone()))
        .collect();
    attributes.push(KeyValue::new(semconv::SERVICE_INSTANCE_ID, instance_id));
    attributes.push(KeyValue::new(
        semconv::DEPLOYMENT_ENVIRONMENT_NAME,
        config.environment.clone(),
    ));
    attributes.push(KeyValue::new(
        LEGACY_ENVIRONMENT,
        config.environment.clone(),
    ));
    if let Some(version) = &config.service_version {
        attributes.push(KeyValue::new(semconv::SERVICE_VERSION, version.clone()));
    }
    Resource::builder()
        .with_service_name(config.service_name.clone())
        .with_attributes(attributes)
        .build()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use opentelemetry::Key;

    fn get(resource: &Resource, key: &'static str) -> Option<String> {
        resource
            .get(&Key::from_static_str(key))
            .map(|v| v.to_string())
    }

    #[test]
    fn explicit_keys_present() {
        let config = TelemetryConfig::builder()
            .service_name("svc")
            .service_version("1.2.3")
            .service_instance_id("pod-1")
            .environment("staging")
            .finish();
        let resource = build(&config);
        assert_eq!(
            get(&resource, semconv::SERVICE_NAME).as_deref(),
            Some("svc")
        );
        assert_eq!(
            get(&resource, semconv::SERVICE_VERSION).as_deref(),
            Some("1.2.3")
        );
        assert_eq!(
            get(&resource, semconv::SERVICE_INSTANCE_ID).as_deref(),
            Some("pod-1")
        );
        assert_eq!(
            get(&resource, semconv::DEPLOYMENT_ENVIRONMENT_NAME).as_deref(),
            Some("staging")
        );
        assert_eq!(
            get(&resource, LEGACY_ENVIRONMENT).as_deref(),
            Some("staging")
        );
        assert_eq!(
            get(&resource, semconv::TELEMETRY_SDK_LANGUAGE).as_deref(),
            Some("rust")
        );
        assert!(get(&resource, semconv::TELEMETRY_SDK_VERSION).is_some());
    }

    #[test]
    fn instance_id_defaults_to_uuid() {
        let resource = build(&TelemetryConfig::default());
        let id = get(&resource, semconv::SERVICE_INSTANCE_ID).unwrap();
        assert_eq!(id.len(), 36, "{id}");
        assert_eq!(id.matches('-').count(), 4, "{id}");
        assert!(uuid::Uuid::parse_str(&id).is_ok());
    }

    #[test]
    fn generic_attributes_cannot_override_reserved_keys() {
        let config = TelemetryConfig::builder()
            .service_name("real")
            .resource_attribute("service.name", "spoofed")
            .resource_attribute("deployment.environment.name", "spoofed")
            .resource_attribute("team", "core")
            .finish();
        let resource = build(&config);
        assert_eq!(
            get(&resource, semconv::SERVICE_NAME).as_deref(),
            Some("real")
        );
        assert_eq!(
            get(&resource, semconv::DEPLOYMENT_ENVIRONMENT_NAME).as_deref(),
            Some("development")
        );
        assert_eq!(get(&resource, "team").as_deref(), Some("core"));
    }
}
