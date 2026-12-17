const words = {
  home: 'Prepare seu cartão|Prepare your card|Prepara tu tarjeta|Подготовьте карту|准备存储卡',
  intro:
    'Instale o ArcherOS ou ajuste a tela do console.|Install ArcherOS or change your display settings.|Instala ArcherOS o ajusta la pantalla de la consola.|Установите ArcherOS или настройте экран консоли.|安装 ArcherOS 或调整掌机屏幕。',
  flash: 'Gravar cartão|Flash card|Grabar tarjeta|Записать карту|写入存储卡',
  install:
    'Instalar o sistema no microSD|Install the system on a microSD card|Instalar el sistema en la microSD|Установить систему на microSD|将系统安装到 microSD',
  display: 'Trocar a tela|Change display|Cambiar pantalla|Сменить экран|更换屏幕',
  only: 'Alterar apenas o arquivo da tela|Replace only the display file|Cambiar solo el archivo de pantalla|Заменить только файл экрана|仅替换屏幕文件',
  virtual:
    'Disponível no cartão virtual|Available on the virtual card|Disponible en la tarjeta virtual|Только на виртуальной карте|仅适用于虚拟卡',
  guide: 'Guia de instalação|Installation guide|Guía de instalación|Руководство по установке|安装指南',
  model: 'Console|Console|Consola|Консоль|掌机',
  image: 'Imagem|Image|Imagen|Образ|镜像',
  screen: 'Tela|Display|Pantalla|Экран|屏幕',
  card: 'Cartão|Card|Tarjeta|Карта|存储卡',
  review: 'Revisão|Review|Revisión|Проверка|确认',
  console:
    'Qual é o seu console?|Which console do you have?|¿Qué consola tienes?|Какая у вас консоль?|你的掌机型号是？',
  board:
    'Escolha a versão da placa do seu aparelho.|Select the board inside your console.|Elige la placa de tu consola.|Выберите версию платы консоли.|选择掌机的主板版本。',
  clone: 'Imagem clone|Clone image|Imagen clon|Образ клона|克隆版镜像',
  original: 'Imagem original|Original image|Imagen original|Оригинальный образ|原版镜像',
  system: 'Imagem do sistema|System image|Imagen del sistema|Образ системы|系统镜像',
  from: 'Escolha de onde vem a imagem do ArcherOS.|Choose a source for the ArcherOS image.|Elige el origen de la imagen de ArcherOS.|Выберите источник образа ArcherOS.|选择 ArcherOS 镜像来源。',
  latest:
    'Baixar a versão mais recente|Download latest version|Descargar la última versión|Скачать последнюю версию|下载最新版本',
  local: 'Usar arquivo local|Use a local file|Usar archivo local|Выбрать локальный файл|使用本地文件',
  save: 'Só baixar, sem gravar|Download only|Solo descargar|Только скачать|仅下载',
  integrity:
    'O Flasher verifica a integridade do download antes de gravar.|Flasher checks the download before writing.|Flasher comprueba la descarga antes de grabar.|Flasher проверяет загрузку перед записью.|写入前会检查下载的镜像。',
  panel: 'Tela do console|Console display|Pantalla de la consola|Экран консоли|掌机屏幕',
  match:
    'Use o arquivo .dtbo que corresponde à sua tela.|Use the .dtbo file for your display.|Usa el archivo .dtbo de tu pantalla.|Используйте файл .dtbo для своего экрана.|使用与屏幕匹配的 .dtbo 文件。',
  selected: 'Arquivo selecionado|Selected file|Archivo seleccionado|Выбранный файл|已选择文件',
  pick: 'Escolher arquivo|Choose file|Elegir archivo|Выбрать файл|选择文件',
  other: 'Escolher outro arquivo|Choose another file|Elegir otro archivo|Выбрать другой файл|选择其他文件',
  need: 'Precisa gerar o arquivo?|Need to generate the file?|¿Necesitas crear el archivo?|Нужно создать файл?|需要生成文件？',
  generate:
    'Use o DTB original do console para criar o arquivo da sua tela.|Create the display file using the original DTB from your console.|Usa el DTB original de la consola para crear el archivo de pantalla.|Создайте файл экрана из исходного DTB консоли.|使用掌机原始 DTB 生成屏幕文件。',
  generator: 'Abrir gerador|Open generator|Abrir generador|Открыть генератор|打开生成器',
  skip: 'Pular e colocar o arquivo depois|Skip and add the file later|Omitir y añadir el archivo después|Добавить файл позже|跳过，稍后添加文件',
  choose: 'Escolha o cartão|Choose your card|Elige la tarjeta|Выберите карту|选择存储卡',
  capacity:
    'Confira o leitor e a capacidade antes de continuar.|Check the reader and capacity before continuing.|Comprueba el lector y la capacidad antes de continuar.|Проверьте устройство и объём карты.|继续前请核对读卡器和容量。',
  refresh: 'Atualizar lista|Refresh list|Actualizar lista|Обновить список|刷新列表',
  erase:
    'A gravação apaga todos os dados do cartão selecionado.|Writing erases all data on the selected card.|Se borrarán todos los datos de la tarjeta seleccionada.|Все данные выбранной карты будут удалены.|写入会清除所选卡上的所有数据。',
  reviewBtn: 'Revisar|Review|Revisar|Проверить|确认',
  confirm:
    'Confira antes de gravar|Check before writing|Comprueba antes de grabar|Проверьте перед записью|写入前请确认',
  reader: 'Leitor|Reader|Lector|Картридер|读卡器',
  device: 'Unidade|Drive|Unidad|Диск|设备',
  verify:
    'Verificar o cartão depois de gravar|Verify the card after writing|Verificar la tarjeta al terminar|Проверить карту после записи|写入后校验存储卡',
  danger:
    'Todos os dados deste cartão serão apagados. Essa ação é irreversível.|All data on this card will be erased. This cannot be undone.|Se borrarán todos los datos de esta tarjeta. Esta acción es irreversible.|Все данные на карте будут удалены без возможности восстановления.|此卡上的所有数据都将被清除，操作无法撤销。',
  write: 'Apagar e gravar|Erase and write|Borrar y grabar|Стереть и записать|清除并写入',
  writing: 'Gravando no cartão|Writing to card|Grabando en la tarjeta|Запись на карту|正在写入存储卡',
  checking: 'Verificando o cartão|Verifying card|Verificando la tarjeta|Проверка карты|正在校验存储卡',
  prepare: 'Preparar a imagem|Prepare image|Preparar la imagen|Подготовка образа|准备镜像',
  transfer: 'Gravar no cartão|Write to card|Grabar en tarjeta|Запись на карту|写入存储卡',
  check: 'Verificar os dados|Verify data|Verificar datos|Проверка данных|校验数据',
  wait: 'Mantenha o cartão conectado até o fim da operação.|Keep the card connected until the operation finishes.|Mantén la tarjeta conectada hasta que termine.|Не извлекайте карту до конца операции.|请等待操作完成后再断开存储卡。',
  done: 'Cartão pronto|Card ready|Tarjeta lista|Карта готова|存储卡已准备好',
  verified: 'Gravação verificada|Write verified|Grabación verificada|Запись проверена|写入已校验',
  eject:
    'Ejete o cartão com segurança e coloque-o no slot de sistema do console desligado.|Safely eject the card and insert it in the system slot with the console off.|Expulsa la tarjeta e insértala en la ranura del sistema con la consola apagada.|Безопасно извлеките карту и вставьте её в системный слот выключенной консоли.|安全弹出存储卡，在掌机关机时插入系统卡槽。',
  boot: 'Na primeira inicialização, aguarde o sistema preparar o cartão.|On first boot, wait for the system to prepare the card.|En el primer inicio, espera mientras el sistema prepara la tarjeta.|При первом запуске дождитесь подготовки карты.|首次启动时请等待系统准备好存储卡。',
  again: 'Gravar outro|Write another|Grabar otra|Записать ещё|写入另一张',
  finish: 'Concluir|Finish|Finalizar|Готово|完成',
  lost: 'Leitor desconectado|Reader disconnected|Lector desconectado|Картридер отключён|读卡器已断开',
  mismatch: 'Falha na verificação|Verification failed|Falló la verificación|Ошибка проверки|校验失败',
  interrupted: 'Gravação interrompida|Write interrupted|Grabación interrumpida|Запись прервана|写入已中断',
  different: 'Dados divergentes|Data mismatch|Datos diferentes|Данные различаются|数据不一致',
  reconnect:
    'Reconecte o leitor, confira o cartão e recomece a gravação.|Reconnect the reader and check the card before starting over.|Vuelve a conectar el lector y comprueba la tarjeta antes de volver a grabar.|Подключите картридер и проверьте карту перед повторной записью.|请重新连接读卡器并检查存储卡后再试。',
  retry:
    'Teste outro leitor ou outro cartão e grave de novo.|Try another reader or card and write again.|Prueba otro lector u otra tarjeta y vuelve a grabar.|Попробуйте другой картридер или карту.|请换用其他读卡器或存储卡重试。',
  report: 'Ver relatório de erro|View error report|Ver informe de errores|Отчёт об ошибке|查看错误报告',
  start: 'Início|Home|Inicio|В начало|首页',
  select: 'Escolher cartão|Choose card|Elegir tarjeta|Выбрать карту|选择存储卡',
  apply: 'Aplicar ao cartão|Apply to card|Aplicar a la tarjeta|Применить|应用到存储卡',
  next: 'Continuar|Continue|Continuar|Далее|继续',
  back: 'Voltar|Back|Volver|Назад|返回',
  blocks: 'Blocos|Blocks|Bloques|Блоки|块',
  language: 'Idioma|Language|Idioma|Язык|语言',
}
export const locales = { pt: 'Português', en: 'English', es: 'Español', ru: 'Русский', zh: '中文' }
export const text = (key) =>
  words[key].split('|')[Object.keys(locales).indexOf(document.documentElement.lang.slice(0, 2))]
