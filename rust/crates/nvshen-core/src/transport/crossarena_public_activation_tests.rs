//! Independent activation after main package review; actual public saved route.
#[tokio::test]
async fn crossarena_exact_public_suffix_and_saved_service_confirm_two_missing_participations(){
    super::public_activation_fixture().await;
}
