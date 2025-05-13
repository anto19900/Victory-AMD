# VARIABILI
$tenantId = "df9149c3-4c6b-4ff2-b043-e29f69e928bc"
$clientId = "9de34031-2ce1-49ca-8591-2013d23d6855"
$clientSecret = "9608Q~.KRW2pf3BAazUNuE4DxaFurKxa1a.Wdasx"
$workspaceId = "fb893031-a258-41e9-b72b-ac39d76c3cee"
 
# Get Token for Microsoft Graph
$graphToken = (Invoke-RestMethod -Uri "https://login.microsoftonline.com/$tenantId/oauth2/v2.0/token" -Method POST -Body @{
    client_id = $clientId
    scope = "https://graph.microsoft.com/.default"
    client_secret = $clientSecret
    grant_type = "client_credentials"
}).access_token
 
# Get Token for Log Analytics
$laToken = (Invoke-RestMethod -Uri "https://login.microsoftonline.com/$tenantId/oauth2/token" -Method POST -Body @{
    resource = "https://api.loganalytics.io/"
    client_id = $clientId
    client_secret = $clientSecret
    grant_type = "client_credentials"
}).access_token
 
# Query Log Analytics
$kql = "Heartbeat | where Category contains 'Azure Monitor Agent'|where OSType has 'Windows'"
$logResult = Invoke-RestMethod -Uri "https://api.loganalytics.io/v1/workspaces/$workspaceId/query" -Headers @{ Authorization = "Bearer $laToken" } -Method POST -Body (@{ query = $kql } | ConvertTo-Json -Depth 5 -Compress)
 
# Ciclo su tutti gli utenti trovati
foreach ($row in $logResult.tables[0].rows) {
    $upn = $row[0]
    $valore = $row[1]
 
    # Recupera ID utente
    $user = Invoke-RestMethod -Headers @{ Authorization = "Bearer $graphToken" } -Uri "https://graph.microsoft.com/v1.0/users/$upn" -Method GET
    $userId = $user.id
 
    # Prepara il corpo della patch
    $body = @{
        customSecurityAttributes = @{
            NomeSet = @AttributiAde{ # <-- Sostituisci con il nome del tuo set
                TierUtente = @{
                    values = @($valore)
                }
            }
        }
    } | ConvertTo-Json -Depth 10 -Compress
 
    # PATCH su Graph API
    Invoke-RestMethod -Headers @{
        Authorization = "Bearer $graphToken"
        "Content-Type" = "application/json"
    } -Uri "https://graph.microsoft.com/v1.0/users/$userId" -Method PATCH -Body $body
}
    Invoke-RestMethod -Headers @{
        Authorization = "Bearer $graphToken"
        "Content-Type" = "application/json"
    } -Uri "https://graph.microsoft.com/v1.0/users/$userId" -Method PATCH -Body $body
}