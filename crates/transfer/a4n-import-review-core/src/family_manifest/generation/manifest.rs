mod references;
mod shape;

use crate::family_manifest::ProjectFamilyPackage;

pub(in crate::family_manifest) fn validate_generation_manifest(
    package: &ProjectFamilyPackage,
    validated_canvas_specs: &std::collections::HashSet<i64>,
) -> Result<(), String> {
    shape::validate_generation_shape_manifest(package)?;
    references::validate_generation_reference_manifest(package, validated_canvas_specs)
}
