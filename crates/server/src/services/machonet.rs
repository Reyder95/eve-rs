//! The network itself: which services there are, and what time it is.

use wire::PyValue;

use crate::clock;
use crate::packet::Call;
use crate::services::Answer;

/// Every service the client may call, as the recording lists them. Most can be called from
/// anywhere. The rest live with something in the session, such as the station the player is
/// docked in, and the client sends those calls to the node that has it.
const SERVICES: &[(&str, Option<&str>)] = &[
    ("machoNet", None),
    ("config", None),
    ("cache", None),
    ("objectCaching", None),
    ("alert", None),
    ("authentication", None),
    ("account", None),
    ("bannedwords", None),
    ("storeManager", None),
    ("vaultManager", None),
    ("FastCheckoutService", None),
    ("kiringMgr", None),
    ("contextualOfferMgr", None),
    ("charUnboundMgr", None),
    ("charMgr", None),
    ("characterEnergyMgr", None),
    ("corpRegistry", None),
    ("allianceRegistry", None),
    ("corpmgr", None),
    ("corpRecProxy", None),
    ("fwCharacterEnlistmentMgr", None),
    ("corpStationMgr", None),
    ("officeManager", None),
    ("itemLocking", None),
    ("stationSvc", None),
    ("station", Some("station")),
    ("ship", Some("station")),
    ("map", None),
    ("dynamicBountyMgr", None),
    ("dynamicResourceCacheMgr", None),
    ("essMgr", None),
    ("marketProxy", None),
    ("structureDirectory", None),
    ("structureVulnerability", None),
    ("structureCargoDelivery", None),
    ("structureDeliveries", None),
    ("structure", None),
    ("structureCynoBeaconMgr", None),
    ("structureJumpBridgeMgr", None),
    ("structureDeployment", None),
    ("structureProfiles", None),
    ("structureControl", None),
    ("structureDocking", None),
    ("structureHangarViewMgr", None),
    ("fwWarzoneSolarsystem", None),
    ("localizationServer", None),
    ("serviceGatewayMgr", None),
    ("publicQaToolsServer", None),
    ("infoGatheringMgr", None),
    ("loadService", None),
    ("beyonce", Some("solarsystem2")),
    ("eject", Some("solarsystem2")),
    ("planetMgr", Some("solarsystem2")),
    ("planetOrbitalRegistryBroker", Some("solarsystem2")),
    ("posMgr", Some("solarsystem2")),
    ("scanMgr", None),
    ("miningScanMgr", None),
    ("characterMiningLedger", None),
    ("corpMiningLedger", None),
    ("inSpaceCompressionMgr", None),
    ("structureCompressionMgr", None),
    ("dogmaIM", Some("character")),
    ("invbroker", Some("station")),
    ("trademgr", Some("station")),
    ("tradeMgr", Some("station")),
    ("charFittingMgr", None),
    ("corpFittingMgr", None),
    ("allianceFittingMgr", None),
    ("superWeaponMgr", None),
    ("LSC", None),
    ("chatAuthenticationService", None),
    ("onlineStatus", None),
    ("billMgr", None),
    ("corporationSvc", None),
    ("voteManager", None),
    ("warRegistry", None),
    ("warStatisticMgr", None),
    ("warsInfoMgr", None),
    ("mutualWarInviteMgr", None),
    ("peaceTreatyMgr", None),
    ("lookupSvc", None),
    ("certificateMgr", None),
    ("tutorialSvc", None),
    ("operationsManager", None),
    ("air_npe", None),
    ("nes_intro", None),
    ("agentMgr", None),
    ("epicArcStatus", None),
    ("bookmarkMgr", None),
    ("accessGroupBookmarkMgr", None),
    ("ownerGroupManager", None),
    ("calendarMgr", None),
    ("calendarProxy", None),
    ("standing2", None),
    ("missionTrackerMgr", None),
    ("dungeonExplorationMgr", None),
    ("dungeonInstanceCacheMgr", None),
    ("RWManager", None),
    ("shipCasterLandingPadMgr", None),
    ("shipCasterLauncherMgr", None),
    ("shipcasterTravelMgr", None),
    ("starterShipcasterTravelMgr", None),
    ("randomJumpMgr", None),
    ("warpVectorMgr", None),
    ("encodedItems", None),
    ("shipStanceMgr", None),
    ("ingamereport", None),
    ("eveguard_report", None),
    ("petitioner", None),
    ("tourneyMgr", None),
    ("survey", None),
    ("userSvc", None),
    ("structureGuests", None),
    ("skillMgr", None),
    ("skillMgr2", None),
    ("skillHandler", None),
    ("wormholeMgr", None),
    ("alphaInjectorMgr", None),
    ("nonDiminishingInjectionMgr", None),
    ("contractMgr", None),
    ("contractProxy", None),
    ("blueprintManager", None),
    ("facilityManager", None),
    ("industryManager", None),
    ("industryMonitor", None),
    ("repairSvc", Some("station")),
    ("repackagingSvc", None),
    ("reprocessingSvc", Some("station")),
    ("insuranceSvc", Some("station")),
    ("jumpCloneSvc", None),
    ("LPSvc", Some("station")),
    ("LPStoreMgr", Some("station")),
    ("publicGatewaySvc", None),
    ("slash", None),
    ("subscriptionMgr", None),
    ("multiLoginBlocker", None),
    ("raffleProxy", None),
    ("raffleMgr", None),
    ("crateService", None),
    ("loginCampaignManager", None),
    ("seasonalLoginCampaignManager", None),
    ("loginRewardFacilities", None),
    ("rewardMgr", None),
];

/// Answers for `machoNet` and `pingService`.
pub fn call(call: &Call) -> Answer {
    match call.method.as_str() {
        "GetServiceInfo" => Answer::Result(service_info()),
        "GetTime" => Answer::Result(PyValue::PyInteger(clock::now())),
        // Keeps an idle connection open. The client ignores the answer
        "Ping" => Answer::Result(PyValue::PyNone),
        "GetClusterGameStatisticsForClient" => Answer::Result(pilot_counts()),
        _ => Answer::Unhandled,
    }
}

/// The pilots in each solar system, how many of them are docked, and what to divide both by.
/// Nobody is counted yet.
fn pilot_counts() -> PyValue {
    PyValue::PyTuple(vec![
        PyValue::PyDict(vec![]),
        PyValue::PyDict(vec![]),
        PyValue::PyInteger(1),
    ])
}

/// A dict of each service's name, and what it lives with if anything.
fn service_info() -> PyValue {
    let mut services = Vec::new();

    for (name, lives_with) in SERVICES {
        let place = match lives_with {
            Some(place) => PyValue::PyString(place.as_bytes().to_vec()),
            None => PyValue::PyNone,
        };

        services.push((PyValue::PyString(name.as_bytes().to_vec()), place));
    }

    PyValue::PyDict(services)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machonet_call(method: &str) -> Call {
        Call {
            service: "machoNet".to_string(),
            method: method.to_string(),
            args: PyValue::PyTuple(vec![]),
            kwargs: PyValue::PyDict(vec![]),
            inventory: None,
        }
    }

    #[test]
    fn the_service_info_lists_every_service_like_the_recording() {
        let services = match call(&machonet_call("GetServiceInfo")) {
            Answer::Result(PyValue::PyDict(services)) => services,
            other => panic!("expected a dict, got {other:?}"),
        };

        assert_eq!(services.len(), 143);

        assert_eq!(
            services[0],
            (PyValue::PyString(b"machoNet".to_vec()), PyValue::PyNone)
        );

        assert_eq!(
            services[50],
            (
                PyValue::PyString(b"beyonce".to_vec()),
                PyValue::PyString(b"solarsystem2".to_vec())
            )
        );
    }

    #[test]
    fn get_time_gives_eve_time() {
        let before = clock::now();

        let time = match call(&machonet_call("GetTime")) {
            Answer::Result(PyValue::PyInteger(time)) => time,
            other => panic!("expected a number, got {other:?}"),
        };

        assert!(time >= before);
        assert!(time <= clock::now());
    }

    #[test]
    fn no_pilots_are_counted() {
        let counts = PyValue::PyTuple(vec![
            PyValue::PyDict(vec![]),
            PyValue::PyDict(vec![]),
            PyValue::PyInteger(1),
        ]);

        assert_eq!(
            call(&machonet_call("GetClusterGameStatisticsForClient")),
            Answer::Result(counts)
        );
    }

    #[test]
    fn other_methods_are_unhandled() {
        assert_eq!(
            call(&machonet_call("GetClusterSessionStatistics")),
            Answer::Unhandled
        );
    }
}
