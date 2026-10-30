use crate::storage::{MapBoundary, MapKeys, MapValues, SharedAccess};
use rils_value::DynamicValue;

impl MapKeys for SharedAccess<'_> {
    type KeysOutput = Result<Vec<DynamicValue>, String>;
    fn keys_cloned(&self) -> Self::KeysOutput {
        self.clone_parameters(0)
    }
}

impl MapValues for SharedAccess<'_> {
    type ValuesOutput = Result<Vec<DynamicValue>, String>;
    fn values_cloned(&self) -> Self::ValuesOutput {
        self.clone_parameters(1)
    }
}

impl MapBoundary for SharedAccess<'_> {
    type BoundaryOutput = Result<Option<DynamicValue>, String>;
    fn first_key_cloned(&self) -> Self::BoundaryOutput {
        self.clone_parameter_boundary(0, false)
    }
    fn last_key_cloned(&self) -> Self::BoundaryOutput {
        self.clone_parameter_boundary(0, true)
    }
}

impl SharedAccess<'_> {
    fn clone_parameter(&self, index: usize, parameter: usize) -> Result<DynamicValue, String> {
        self.services.clone_value(
            self.schema
                .project(self.view.sequence_item(index)?, parameter)?,
        )
    }

    fn clone_parameters(&self, parameter: usize) -> Result<Vec<DynamicValue>, String> {
        (0..self.view.sequence_len()?)
            .map(|index| self.clone_parameter(index, parameter))
            .collect()
    }

    fn clone_parameter_boundary(
        &self,
        parameter: usize,
        last: bool,
    ) -> Result<Option<DynamicValue>, String> {
        let len = self.view.sequence_len()?;
        if len == 0 {
            return Ok(None);
        }
        self.clone_parameter(if last { len - 1 } else { 0 }, parameter)
            .map(Some)
    }
}
