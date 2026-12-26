// SPDX-License-Identifier: GPL-3.0-or-later

//! Resource-specific batch rounding and the physical payload limit for a single freight vehicle.

const MIN_POSITIVE_AMOUNT: f32 = 0.000_1;

/// Accumulate one production day's net output, rounded up to a legal batch and
/// capped at the largest legal load. A small producer need not fill an entire truck.
pub(crate) fn export_dispatch_target_kg(
    daily_net_output: f32,
    shipment_batch_kg: f32,
    payload_kg: f32,
) -> f32 {
    let full_load = (payload_kg / shipment_batch_kg).floor() * shipment_batch_kg;
    ((daily_net_output / shipment_batch_kg).ceil().max(1.0) * shipment_batch_kg).min(full_load)
}

/// Fits a requested input load to stock, cash, batch quantum and physical payload limits.
pub(crate) fn quantize_requested_amount(
    desired_amount: f32,
    available_amount: f32,
    affordable_amount: f32,
    shipment_batch_kg: f32,
    allow_emergency: bool,
    payload_kg: f32,
) -> Option<f32> {
    let max_amount = desired_amount.min(available_amount).min(affordable_amount);
    quantize_capped_amount(
        max_amount,
        shipment_batch_kg,
        allow_emergency,
        payload_kg,
    )
}

pub(super) fn quantize_export_amount(
    available_amount: f32,
    shipment_batch_kg: f32,
    payload_kg: f32,
) -> Option<f32> {
    quantize_capped_amount(available_amount, shipment_batch_kg, false, payload_kg)
}

/// Whether unreserved stock can fill a legal batch within one physical vehicle's payload.
pub(super) fn fills_one_batch(amount: f32, batch_kg: f32, payload_kg: f32) -> bool {
    quantize_capped_amount(amount, batch_kg, true, payload_kg).is_some()
}

fn quantize_capped_amount(
    max_amount: f32,
    shipment_batch_kg: f32,
    allow_emergency: bool,
    payload_kg: f32,
) -> Option<f32> {
    if max_amount <= MIN_POSITIVE_AMOUNT || shipment_batch_kg <= 0.0 {
        return None;
    }
    // One shipment owns exactly one carrier. Excess stock remains for later orders;
    // never allocate a list of trucks or duplicate the full payment for a split load.
    let quantum = shipment_batch_kg;
    let max_amount = max_amount.min(payload_kg);
    let quantized = ((max_amount / quantum).floor() * quantum).min(max_amount);
    if quantized <= MIN_POSITIVE_AMOUNT {
        return None;
    }
    if quantized >= shipment_batch_kg || allow_emergency {
        Some(quantized)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_dispatch_lots_follow_daily_output_within_payload() {
        assert_eq!(export_dispatch_target_kg(200.0, 50.0, 20_000.0), 200.0);
        assert_eq!(export_dispatch_target_kg(120.0, 40.0, 20_000.0), 120.0);
        assert_eq!(export_dispatch_target_kg(12.0, 50.0, 20_000.0), 50.0);
        assert_eq!(
            export_dispatch_target_kg(36_000.0, 50.0, 20_000.0),
            20_000.0
        );
        assert_eq!(
            export_dispatch_target_kg(36_000.0, 300.0, 20_000.0),
            19_800.0
        );
    }

    #[test]
    fn a_full_load_only_batch_ships_whole_or_not_at_all() {
        for payload in [20_000.0, 40_000.0] {
            assert_eq!(export_dispatch_target_kg(90_000.0, payload, payload), payload);
            assert_eq!(export_dispatch_target_kg(36_250.0, 50.0, payload), payload.min(36_250.0));
            assert_eq!(quantize_export_amount(90_000.0, 50.0, payload), Some(payload));
            for emergency in [false, true] {
                let order = |affordable| {
                    let (want, stock) = (320_000.0, f32::MAX);
                    quantize_requested_amount(want, stock, affordable, payload, emergency, payload)
                };
                assert_eq!(order(f32::INFINITY), Some(payload));
                assert_eq!(order(payload.next_down()), None);
            }
        }
    }

    #[test]
    fn batch_size_and_vehicle_payload_are_independent() {
        assert_eq!(
            quantize_export_amount(36_250.0, 50.0, 20_000.0),
            Some(20_000.0)
        );
        assert_eq!(
            quantize_export_amount(16_250.0, 50.0, 20_000.0),
            Some(16_250.0)
        );
        assert_eq!(quantize_export_amount(400.0, 50.0, 20_000.0), Some(400.0));
        assert_eq!(quantize_export_amount(49.0, 50.0, 20_000.0), None);
        assert_eq!(
            quantize_requested_amount(30_000.0, 28_000.0, 25_000.0, 100.0, false, 20_000.0),
            Some(20_000.0)
        );
        assert_eq!(
            quantize_requested_amount(30_000.0, 28_000.0, 340.0, 100.0, false, 20_000.0),
            Some(300.0)
        );
        assert_eq!(
            quantize_export_amount(40.0, 0.0, 20_000.0),
            None,
            "services cannot become cargo"
        );
    }
}
