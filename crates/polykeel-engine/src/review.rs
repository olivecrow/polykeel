use super::*;
pub fn image_id(image: &ReferenceImage) -> &str {
    match image {
        ReferenceImage::WorldPlane { id, .. } | ReferenceImage::CameraOverlay { id, .. } => id,
    }
}
impl Session {
    pub fn review_patch(&mut self, req: ReviewPatchRequest) -> Result<ReviewPatchResult> {
        let hash = digest(&req)?;
        if let Some((h, r)) = self.review_ops.get(&req.operation_id) {
            if hash == *h {
                return Ok(r.clone());
            }
            return Err(error(
                DiagnosticCode::OperationIdConflict,
                &req.operation_id,
            ));
        }
        let doc = self.document()?;
        if req.schema_version != 1
            || req.scene_id != doc.scene_id
            || req.ops.is_empty()
            || req.operation_id.is_empty()
        {
            return Err(invalid("invalid review request"));
        }
        if req.base_review_revision != self.review_revision() {
            return Err(error(
                DiagnosticCode::RevisionConflict,
                "base_review_revision mismatch",
            ));
        }
        let mut state = self.review.clone().unwrap();
        let images = &mut state.reference_images;
        for op in req.ops {
            use ReviewPatchOp::*;
            match op {
                AddReferenceImage { image, .. } => {
                    if images.iter().any(|x| image_id(x) == image_id(&image)) {
                        return Err(invalid("duplicate reference image"));
                    }
                    supported(&image)?;
                    images.push(*image);
                }
                RemoveReferenceImage { id, .. } => {
                    let i = images
                        .iter()
                        .position(|x| image_id(x) == id)
                        .ok_or_else(|| invalid("missing reference image"))?;
                    images.remove(i);
                }
                ClearReferenceImages { .. } => images.clear(),
                UpdateReferenceImage { id, changes, .. } => {
                    let image = images
                        .iter_mut()
                        .find(|x| image_id(x) == id)
                        .ok_or_else(|| invalid("missing reference image"))?;
                    let mut data = json!(image);
                    for (k, v) in json!(changes).as_object().unwrap() {
                        data[k] = v.clone();
                    }
                    *image = serde_json::from_value(data).map_err(invalid)?;
                    supported(image)?;
                }
                AlignCamera {
                    camera,
                    reference_id,
                    ..
                } => {
                    let Some(ReferenceImage::CameraOverlay {
                        camera: target,
                        projection,
                        fov_deg,
                        ortho_height,
                        ..
                    }) = images.iter().find(|x| image_id(x) == reference_id)
                    else {
                        return Err(invalid("missing camera overlay"));
                    };
                    if target != &camera {
                        return Err(invalid("wrong review camera"));
                    }
                    let cams = state.cameras.get_or_insert_with(BTreeMap::new);
                    let mut cam = cams
                        .get(&camera)
                        .or_else(|| doc.cameras.get(&camera))
                        .cloned()
                        .ok_or_else(|| invalid("unknown camera"))?;
                    cam.projection = Some(*projection);
                    cam.fov_deg = fov_deg.or(cam.fov_deg);
                    cam.ortho_height = ortho_height.or(cam.ortho_height);
                    cams.insert(camera, cam);
                }
            }
        }
        state.review_revision.0 += 1;
        let result = ReviewPatchResult {
            schema_version: 1,
            scene_id: req.scene_id,
            base_review_revision: req.base_review_revision,
            new_review_revision: state.review_revision,
            operation_id: req.operation_id.clone(),
            applied: true,
            reference_images: images.iter().map(|v| image_id(v).into()).collect(),
            artifacts: None,
            extensions: Extensions::new(),
        };
        self.review = Some(state);
        self.review_ops
            .insert(req.operation_id, (hash, result.clone()));
        Ok(result)
    }
}

// Check the merged state before publication, including dry-run and update patches.
fn supported(image: &ReferenceImage) -> Result<()> {
    match image {
        ReferenceImage::WorldPlane {
            preserve_aspect,
            flip_x,
            flip_y,
            double_sided,
            align_anchor,
            align_part,
            ..
        } => {
            if preserve_aspect.is_some()
                || flip_x.is_some()
                || flip_y.is_some()
                || double_sided.is_some()
            {
                return Err(invalid(
                    "world_plane does not support preserve_aspect, flip_x, flip_y or double_sided. Omit height for the image aspect ratio",
                ));
            }
            if align_anchor.is_some() && align_part.is_none() {
                return Err(invalid("align_anchor requires align_part"));
            }
        }
        ReferenceImage::CameraOverlay {
            offset_px,
            scale,
            rotation_deg,
            principal_point,
            crop,
            projection,
            fov_deg,
            ortho_height,
            ..
        } => {
            if offset_px.is_some()
                || scale.is_some()
                || rotation_deg.is_some()
                || principal_point.is_some()
                || crop.is_some()
            {
                return Err(invalid(
                    "camera_overlay does not support offset_px, scale, rotation_deg, principal_point or crop. Use fit or prepare the input image",
                ));
            }
            if (*projection == Projection::Orthographic && fov_deg.is_some())
                || (*projection == Projection::Perspective && ortho_height.is_some())
            {
                return Err(invalid("reference lens field does not match projection"));
            }
        }
    }
    Ok(())
}
