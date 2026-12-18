# Preview models

Ordinary meshes the material window's Model shape shows (U203, ADR 0322). They are our own
geometry — a handle bar on two posts, an L-shaped support bracket and a fluted rosette — written
as binary STL and compiled into the binary from this folder (`app/src/material_preview.rs`,
`preview_model`). The preview wears the material under edit on the model's triangles, so a model
carries no texture or material of its own.

The owner replaces or adds proper models here later; a person's own model is picked from the Model
shape's `Choose model…` button and read with the same import reader (STL or binary glTF), so it
never enters a material library or a document. No supplier or third-party model is bundled.
