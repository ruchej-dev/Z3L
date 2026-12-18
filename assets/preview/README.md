# Preview models

Ordinary meshes the material window's Model shape shows (U203, ADR 0322). They are our own
geometry — the owner's carved Pozitano facade (the reference model, U205), a handle bar on two
posts, an L-shaped support bracket and a fluted rosette — compiled into the binary from this
folder (`app/src/material_preview.rs`, `preview_model`). The preview wears the material under edit
on the model's triangles, so a model carries no texture or material of its own. Pozitano is the
owner's STL and is turned 180° around Z in the preview so its carved facade faces the camera and
the key light; a user model can be turned a quarter at a time with the Model shape's turn button.

The owner replaces or adds proper models here later; a person's own model is picked from the Model
shape's `Choose model…` button and read with the same import reader (STL or binary glTF), so it
never enters a material library or a document. No supplier or third-party model is bundled.
