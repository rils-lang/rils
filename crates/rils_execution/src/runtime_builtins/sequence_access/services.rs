//! Supply declaration metadata without imposing standard-library behavior.
use crate::value::record_codec::NativeRecordCodec;
use rils_stdlib::storage::NativeServices;
pub(super) struct Services(pub NativeRecordCodec);
impl NativeServices for Services {
    fn clone_value(
        &self,
        value: rils_value::DynamicValueRef<'_>,
    ) -> Result<rils_value::DynamicValue, String> {
        self.0.clone_view(value)
    }
}
