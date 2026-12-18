// SPDX-License-Identifier: GPL-3.0-or-later
export const languages = { pt: 'Português', en: 'English', es: 'Español', ru: 'Русский', zh: '中文' }
export const language =
  localStorage.language ||
  (Object.hasOwn(languages, navigator.language.slice(0, 2)) ? navigator.language.slice(0, 2) : 'en')
const index = Object.keys(languages).indexOf(language)
document.documentElement.lang = language === 'pt' ? 'pt-BR' : language

const messages = {
  flash: 'Gravar cartão|Flash card|Grabar tarjeta|Записать карту|写入存储卡',
  install:
    'Instala o ArcherOS no microSD|Install ArcherOS on a microSD|Instala ArcherOS en la microSD|Установить ArcherOS на microSD|将 ArcherOS 安装到 microSD',
  screen: 'Trocar a tela|Change display|Cambiar pantalla|Сменить экран|更换屏幕',
  update:
    'Troca só o arquivo da tela|Replace only the display file|Cambia solo el archivo de pantalla|Заменить только файл экрана|仅替换屏幕文件',
  intro:
    'Conecte um leitor USB ao celular. O slot interno não serve. Neste teste o USB permite apenas leitura. A gravação usa um cartão virtual.|Connect a USB card reader. The internal slot is unsupported. This test reads USB devices and writes only to a virtual card.|Conecta un lector USB. La ranura interna no sirve. Esta prueba solo lee por USB y graba en una tarjeta virtual.|Подключите картридер USB. Встроенный слот не подходит. USB доступен только для чтения. Запись идёт на виртуальную карту.|请连接 USB 读卡器，手机内置卡槽不适用。测试版只能读取 USB 设备，仅写入虚拟卡。',
  language: 'Idioma|Language|Idioma|Язык|语言',
  model: 'Console|Console|Consola|Консоль|掌机',
  paused:
    'Ao tentar de novo, o app confere os dados antes de continuar.|Retry to check saved data and continue.|Vuelve a intentarlo para comprobar los datos y continuar.|Повторите попытку для проверки данных и продолжения.|重试后会验证已保存的数据并继续。',
  console:
    'Qual é o seu console?|Which console do you have?|¿Qué consola tienes?|Какая у вас консоль?|你的掌机型号是？',
  clone: 'Imagem clone|Clone image|Imagen clon|Образ клона|克隆版镜像',
  original: 'Imagem original|Original image|Imagen original|Оригинальный образ|原版镜像',
  next: 'Próximo|Next|Siguiente|Далее|下一步',
  back: 'Voltar|Back|Volver|Назад|返回',
  image: 'Imagem|Image|Imagen|Образ|镜像',
  latest: 'Baixar a mais recente|Download latest|Descargar la última|Скачать последнюю|下载最新版',
  local:
    'Usar um arquivo do celular|Choose a file on this phone|Usar archivo del teléfono|Выбрать файл на телефоне|选择手机上的文件',
  sample: 'Usar imagem de teste|Use test image|Usar imagen de prueba|Тестовый образ|使用测试镜像',
  downloadNote:
    'O app baixa e confere a imagem no celular antes de gravar. A cópia temporária é removida ao concluir.|The image downloads to your phone for validation before writing. The temporary copy is deleted on success.|La imagen se descarga y se valida antes de grabar. La copia temporal se borra al terminar.|Перед записью образ скачивается и проверяется на телефоне. Временная копия удаляется после записи.|先在手机上下载并验证镜像，写入成功后删除临时副本。',
  wifiOnly:
    'Só pelo Wi-Fi (não usar dados móveis)|Wi-Fi only (no mobile data)|Solo por Wi-Fi (sin datos móviles)|Только по Wi-Fi (без мобильных данных)|仅使用 Wi-Fi（不使用移动数据）',
  display: 'Tela do console|Console display|Pantalla de la consola|Экран консоли|掌机屏幕',
  generate:
    'Cada lote pode usar uma tela diferente. Gere o arquivo da sua no site e escolha o .dtbo em Downloads.|Displays vary by batch. Generate your file online and select the .dtbo in Downloads.|La pantalla varía según el lote. Genera el archivo en la web y elige el .dtbo en Descargas.|Экраны зависят от партии. Создайте файл на сайте и выберите .dtbo в загрузках.|不同批次可能使用不同屏幕。请在线生成文件，然后从下载目录选择 .dtbo。',
  generator: 'Abrir o gerador|Open generator|Abrir generador|Открыть генератор|打开生成器',
  pick: 'Escolher arquivo|Choose file|Elegir archivo|Выбрать файл|选择文件',
  other:
    'Escolher outro arquivo|Choose another file|Elegir otro archivo|Выбрать другой файл|选择其他文件',
  black:
    'Sem esse arquivo, a maioria dos consoles liga com a tela preta.|Most consoles boot to a black screen without this file.|Sin este archivo, muchas consolas arrancan con la pantalla negra.|Без файла у большинства консолей при запуске экран останется чёрным.|缺少此文件时，大多数掌机会黑屏。',
  skip: 'Pular e colocar o overlay depois|Skip and add the overlay later|Omitir y añadir el overlay después|Пропустить и добавить оверлей позже|跳过，稍后添加屏幕配置',
  reader: 'Leitor de cartão|Card reader|Lector de tarjetas|Картридер|读卡器',
  none: 'Conecte o leitor USB OTG com o microSD inserido.|Connect a USB OTG reader with the microSD inserted.|Conecta el lector USB OTG con la microSD insertada.|Вставьте microSD и подключите картридер USB OTG.|请插入 microSD 并连接 USB OTG 读卡器。',
  found: 'Leitor encontrado|Reader found|Lector detectado|Картридер найден|已找到读卡器',
  grant: 'Permitir leitura USB|Allow USB access|Permitir lectura USB|Разрешить чтение USB|允许 USB 读取',
  usbIntro: 'Use um leitor USB OTG e um cartão sem dados importantes. Trocar a tela só funciona no cartão virtual.|Use an OTG reader and a spare card. Display changes are virtual only.|Usa un lector OTG y una tarjeta de prueba. El cambio de pantalla es solo virtual.|Нужны OTG и запасная карта. Смена экрана только на виртуальной карте.|请使用 OTG 读卡器和备用卡。更换屏幕仅适用于虚拟卡。',
  access: 'Permitir acesso USB|Allow USB access|Permitir acceso USB|Разрешить доступ USB|允许 USB 访问',
  eraseUsb: 'Todos os dados deste cartão físico serão apagados. Confira o leitor e a capacidade. O app vai reler o cartão e comparar o SHA-256.|All data on this physical card will be erased. Check reader and size. The app will read back and compare SHA-256.|Se borrará toda la tarjeta física. Revisa lector y capacidad. Se verificará con SHA-256.|Все данные на карте будут удалены. Проверьте устройство и объём. Проверка SHA-256 обязательна.|将清除此实体卡的所有数据。请确认读卡器和容量。写入后会回读并校验 SHA-256。',
  acceptUsb: 'Confirmo que posso apagar este cartão USB|I confirm I can erase this USB card|Confirmo que puedo borrar esta tarjeta USB|Подтверждаю стирание карты USB|我确认可清除此 USB 卡',
  usbReady: 'Cartão verificado|Card verified|Tarjeta verificada|Карта проверена|卡已验证',
  usbDone: 'SHA-256 confere. Ejete o cartão antes de retirar.|SHA-256 matched. Eject before removing.|SHA-256 coincide. Expulsa la tarjeta antes de retirarla.|SHA-256 совпадает. Извлеките карту безопасно.|SHA-256 一致。请安全弹出卡。',
  recovered: 'Recuperado|Recovered|Recuperado|Восстановлено|已恢复',
  usbTimeout: 'O leitor USB não respondeu dentro do tempo limite.|The USB reader timed out.|El lector USB no respondió a tiempo.|Истекло время ожидания ответа USB-ридера.|USB 读卡器响应超时。',
  usbTransfer: 'A transferência USB falhou.|USB transfer failed.|La transferencia USB falló.|Ошибка передачи по USB.|USB 传输失败。',
  detached: 'O leitor USB foi desconectado ou a comunicação falhou.|USB disconnected or transfer failed.|USB desconectado o error de transferencia.|USB отключён или ошибка обмена.|USB 断开或传输失败。',
  replaced: 'O cartão ou leitor USB mudou. Confira a seleção.|USB card or reader changed. Check selection.|Cambió la tarjeta o el lector USB.|Карта или устройство USB изменились.|USB 卡或读卡器已更改。',
  partial: 'O cartão pode estar incompleto. Reconecte o leitor e grave de novo desde o início.|Card may be incomplete. Reconnect and flash from the start.|La tarjeta puede estar incompleta. Reconecta y graba desde el principio.|Запись может быть неполной. Подключите заново и повторите с начала.|卡可能未写完。请重新连接并从头写入。',
  readonly: 'USB somente leitura|Read-only USB|USB de solo lectura|USB только для чтения|USB 只读',
  partitions: 'Partições MBR|MBR partitions|Particiones MBR|Разделы MBR|MBR 分区',
  missing:
    'Sem cartão ou falha de leitura. Reconecte o leitor.|No card or read error. Reconnect the reader.|Sin tarjeta o error de lectura. Reconecta el lector.|Нет карты или ошибка чтения. Подключите устройство заново.|未插卡或读取失败。请重新连接读卡器。',
  refresh: 'Atualizar|Refresh|Actualizar|Обновить|刷新',
  sim: 'Cartão virtual|Virtual card|Tarjeta virtual|Виртуальная карта|虚拟卡',
  confirm: 'Confirmar|Confirm|Confirmar|Подтвердить|确认',
  card: 'Cartão|Card|Tarjeta|Карта|存储卡',
  verifyOption:
    'Conferir o cartão depois de gravar|Verify the card after writing|Verificar después de grabar|Проверить карту после записи|写入后校验存储卡',
  erase:
    'O conteúdo do cartão virtual de 32 GB será substituído. O microSD físico ficará intacto.|This replaces the contents of the 32 GB virtual card. The physical microSD stays intact.|Se reemplazará el contenido de la tarjeta virtual de 32 GB. La microSD física seguirá intacta.|Содержимое виртуальной карты 32 ГБ будет заменено. Физическая microSD останется без изменений.|将覆盖 32 GB 虚拟卡的内容，实体 microSD 不受影响。',
  write: 'Apagar e gravar|Erase and write|Borrar y grabar|Стереть и записать|擦除并写入',
  writing: 'Gravando|Writing|Grabando|Запись|正在写入',
  download: 'Baixar a imagem|Download image|Descargar imagen|Скачать образ|下载镜像',
  validate:
    'Validar e preparar a imagem|Validate and prepare image|Validar y preparar la imagen|Проверить и подготовить образ|验证并准备镜像',
  transfer: 'Gravar no cartão|Write card|Grabar tarjeta|Записать карту|写入存储卡',
  check: 'Conferir o cartão|Verify card|Verificar tarjeta|Проверить карту|校验存储卡',
  wait: 'Mantenha o app aberto. A tela ficará ligada até terminar.|Keep the app open. The screen will stay on until finished.|Mantén la aplicación abierta. La pantalla seguirá encendida.|Оставьте приложение открытым. Экран будет включён до завершения.|请保持应用打开，屏幕将保持常亮。',
  stop: 'Cancelar|Cancel|Cancelar|Отменить|取消',
  cancel: 'Operação interrompida|Operation stopped|Operación interrumpida|Операция прервана|操作已停止',
  ready:
    'Cartão virtual pronto|Virtual card ready|Tarjeta virtual lista|Виртуальная карта готова|虚拟卡已就绪',
  untouched:
    'Teste concluído. Nenhum cartão físico foi alterado.|Test complete. No physical card was changed.|Prueba finalizada. No se modificó ninguna tarjeta física.|Тест завершён. Физическая карта не изменена.|测试完成。实体卡未被更改。',
  again: 'Gravar outro|Flash another|Grabar otra|Записать ещё|写入另一张',
  finish: 'Fechar|Close|Cerrar|Закрыть|关闭',
  retry: 'Tentar de novo|Try again|Reintentar|Повторить|重试',
  error: 'Não foi possível concluir|Could not finish|No se pudo completar|Не удалось завершить|无法完成',
  changed:
    'Os dados mudaram. Reinicie a gravação virtual.|Data changed. Restart the virtual write.|Los datos cambiaron. Reinicia la grabación virtual.|Данные изменились. Начните запись заново.|数据已更改，请重新写入虚拟卡。',
  invalid:
    'Arquivo inválido ou incompatível com o console.|Invalid file or console mismatch.|Archivo no válido o incompatible.|Файл повреждён или несовместим.|文件无效或与掌机不兼容。',
  overlay:
    'Escolha um arquivo .dtbo válido.|Choose a valid .dtbo file.|Elige un .dtbo válido.|Выберите файл .dtbo.|请选择有效的 .dtbo 文件。',
  capacity:
    'A imagem não cabe no cartão.|Image too large for card.|La imagen no cabe en la tarjeta.|Образ не помещается на карту.|存储卡空间不足。',
  space:
    'Falta espaço no celular.|Not enough phone storage.|Falta espacio en el teléfono.|Мало места на телефоне.|手机存储空间不足。',
  wifi: 'Conecte-se ao Wi-Fi.|Connect to Wi-Fi.|Conéctate a Wi-Fi.|Подключитесь к Wi-Fi.|请连接 Wi-Fi。',
  network:
    'Verifique a conexão ou escolha um arquivo local.|Check your connection or select a local file.|Revisa la conexión o elige un archivo local.|Проверьте сеть или выберите локальный файл.|请检查网络或选择本地文件。',
  checksum:
    'Falha ao validar SHA-256.|SHA-256 check failed.|Falló la validación SHA-256.|Ошибка проверки SHA-256.|SHA-256 校验失败。',
  verify:
    'Os dados lidos são diferentes.|Readback mismatch.|Los datos leídos no coinciden.|Записанные данные отличаются.|读取的数据不匹配。',
  noCard:
    'Grave primeiro uma imagem no cartão virtual.|Flash the virtual card first.|Graba primero la tarjeta virtual.|Сначала запишите виртуальную карту.|请先写入虚拟卡。',
}
export const t = (key) => messages[key]?.split('|')[index] ?? messages.error.split('|')[index]
